# `verin` Architecture & Design Specification

`verin` is a `#![no_std]` + `alloc`, `#![forbid(unsafe_code)]` Rust library for
parse-don't-validate refinement types. External inputs cross a single audited
construction boundary (`try_new` or gated wire/DB/CLI decoding) against domain
invariants; downstream code receives a zero-cost `#[repr(transparent)]` type
whose invariant is enforced in ordinary stable Rust. Under Verus, the eligible
declarations listed below also carry it as a `#[verifier::type_invariant]`.

## Core Design Principles

1. **Nominal domain types are first-class.**
    `#[verin::domain(...)]`, `#[verin::model]`, `#[verin::check(...)]`, and
    `#[verin::closed_set]` operate on native Rust structs and enums with
    private fields (and a zero-sized `ModelSeal` field preventing
    unvalidated `#[derive(Default)]` / `#[derive(Deserialize)]` bypasses on
    models). `Refined<T, P>` remains the minimal Layer 0 kernel underneath.
    Because macros and the source checker cannot resolve imports, they reject
    these derives by their usual paths even when an import binds the name to
    another derive. All three type macros reject `Deserialize`, `Serialize`,
    and `JsonSchema` (enable `verin`'s `serde` / `schemars` features instead),
    except `#[verin::domain]` accepts a user `#[derive(Serialize)]` under
    `no_serde`, `manual_serde`, or an inactive `serde_cfg(...)`; models and
    domains also reject `Default`, while closed sets accept it with a
    `#[default]` variant. The checker flags derives placed above a Verin
    attribute (`Deserialize` for all three, `Default` for models). Rename the
    import of another derive that uses such a name; for a module-level import
    outside a function, a `self::` path (`self::Default`,
    `self::serde::Deserialize`) also works.
1. **Single audited construction boundary enforced by Rust visibility.**
    `Refined::from_proven` is `pub(in crate::kernel)` inside `verin-core`.
    Neither Layer 1–2 modules, Layer 4 boundary adapters (`serde`, `schemars`,
    `proptest`, `float`, `decimal`, `chrono`, `url`, `uuid`, `regex`,
    `unicode`), nor `verin-macros` proc-macro expansions can call
    `from_proven`—enforced directly by `rustc` and `xtask/src/verify.rs`.
1. **Zero `#[coverage(off)]`, zero `unreachable` panic traps.**
    Every primitive predicate has an exact, minimal atomic error type with no
    unrelated variants. Domain error enums reflect the checks the macro emits:
    two-sided ranges pinned at exactly one known primitive integer or `Duration`
    limit auto-canonicalize into one-sided `AtMost`/`AtLeast` predicates, and
    redundant trailing `non_empty` clauses after an earlier non-empty guarantee
    are pruned. Named bounds alone establish neither a carrier limit nor a
    positive minimum during macro expansion. Because proc macros inspect
    written type syntax rather than resolved aliases, use explicit one-sided
    bounds (`..=100` or `1..`) on integer type aliases such as
    `type Octet = u8`. For pointer-sized carriers,
    only the unsigned minimum (`0` for `usize`, `1` for `NonZeroUsize`) is
    known, and only beside a literal, so write `..=CAP` rather than `0..=CAP`.
    Error variants can remain for bounds covering the entire carrier,
    target-dependent limits, and map lengths ruled out by the key type.
1. **Strict separation of ingress normalization and pure invariants.**
    `Predicate<T>` (`fn check(&T) -> Result<(), Self::Error>`) is always pure,
    always idempotent (`carried == adm`), and order-independent under
    conjunction. Owned constructors and Serde apply `Normalize<T>`
    (`fn normalize(raw: T) -> T`) once at ingress, then check the carried
    predicate, which includes the normalizer's postconditions (such as
    `IsTrimmed`, `IsAsciiTrimmed`, and `IsAsciiUppercase`). Borrowed views
    (`FooRef`) check the carried predicate directly without copying the text;
    the predicate itself may still allocate (for example, for its error).

    For strings, `Schema::denotes_str` and the exported JSON Schema accept
    every valid canonical output, while only exact schemas guarantee rejection
    of every noncanonical string. With `trim` or `trim_ascii`, an opaque schema
    can still accept `" X "` even though the borrowed view rejects it and the
    owned value serializes as `"X"`.
    Invalid pipeline orders become unrepresentable, and constructive
    `proptest` generation works seamlessly even with `trim` + `chars(MIN..=MAX)`.
1. **Heterogeneous conjunction without `ErrorLift` plumbing.**
    `And<A, B>` composes arbitrary error types directly via
    `Either<A::Error, B::Error>`, and `#[verin::domain]` flattens them into the
    domain error enum. There are no `AndLift`, `AllLift`, `AndCollection`,
    `AllMap`, or `*Lift` combinators.
1. **Explicit `CapPolicy` on wire deserialization (zero weak defaults).**
    `DeserializeRule` requires every implementation to declare
    `const CAP_POLICY: CapPolicy` explicitly with no default value, eliminating
    the bug class where a new bounded rule or combinator silently inherits
    uncapped wire buffering.
1. **Zero-`unsafe` borrowed refinements.**
    `borrowed = FooRef` generates a zero-allocation `Copy` lifetime wrapper
    `pub struct FooRef<'a>(Refined<&'a str, ...>)` alongside `Borrow<str>` and
    `AsRef<str>`, preserving `#![forbid(unsafe_code)]` and Verus compatibility.
    Generated `Borrow<T>` impls assume custom `Eq`/`Ord`/`Hash` impls agree
    with the raw carrier's semantics; prefer derived traits on canonical
    storage. Custom predicates and `distinct_by` projections must be pure
    functions of the logical value (independent of allocation address or spare
    capacity) when paired with infallible cloning or mutation rollback.
1. **Invisible Verus plumbing in plain Rust.**
    Plain-Rust consumers see idiomatic Rust (`#[derive(verin::Value)]` for the
    no-interior-mutability contract, `FromStr`, `Borrow<str>`, `serde`,
    `schemars`, `proptest`) with zero Verus terminology. Under
    `cfg(verus_keep_ghost)` (and `verin::verus!`), Verus-eligible declarations
    (primitive integer/index domains, ASCII/UTF-8 string and path domains using
    Verus-supported predicates, `Vec`/`BTreeMap` domains over built-in/integer
    carriers, and models with eligible fields and/or `exec = ..., spec = ...`
    checks) emit `View` (`@`) / `spec_<field>` and `#[verifier::type_invariant]`
    automatically. A model without rules emits only `spec_<field>`, so its
    fields can be mutated in place while each field type keeps its own
    invariant. In plain Rust (without Verus `#[verifier::type_invariant]`), the
    defining module and its descendant modules are inside the trust boundary of
    a `#[verin::model]`: private fields prevent modules outside that subtree
    from mutating fields directly, while methods inside the defining module or
    its descendants that modify inline-constrained or cross-field-checked
    fields must rebuild and revalidate through `try_new` (including methods
    that take `self` and return `Result<Self, _>`, rather than mutating fields
    via `&mut self` or constructing a struct literal directly). In contrast,
    `#[verin::closed_set]` emits `View` (`@`),
    `VerusClosedSet`, and index/wire bijection proofs. Because Verus does not
    assume 64-bit `usize`, Verus-verified `usize` length and index bounds
    (`index_below`, `len`, `len_entries`, `chars`, and `bytes`) must stay
    strictly below `2^32`; bounds `>= 2^32` or `usize::MAX` const paths fail
    Verus verification while bounds `< 2^32` verify. Non-eligible shapes
    (e.g., Unicode trim, `distinct_by`, `predicate(..)`, floats, durations,
    external boundary carriers) fall back to plain Rust. Without the `verus`
    feature, `verin` does not depend on `vstd`. Models with any `&self`
    `#[verin::check]` predicate (including models that mix `&self` checks with
    borrowed-field checks) construct a candidate embedding a `!Clone`/`!Copy`
    `SelfRefModelSeal` that blocks `Copy` and derived `Clone` on rejected
    candidates (code inside the declaring module still follows ordinary Rust
    private-field visibility).
    Models whose checks are exclusively pre-construction borrowed-field
    `#[verin::check(..., exec = ...)]` predicates embed `CheckedModelSeal` in
    plain Rust, allowing derived `Copy`/`Clone` only when all fields are `Copy`
    (while Verus builds synthesize a verified `Clone` impl against
    `#[verifier::type_invariant]` when the struct declares `#[derive(Clone)]`
    without `Copy`). Distinct vector domains require
    `WireInjective` across all Cargo feature sets unless `no_serde` or
    `manual_serde` is set (a `manual_serde` element inside a default `distinct`
    vector needs a handwritten `WireInjective` impl; generated `serde` codecs
    additionally require `SerializeRule` + `DeserializeRule`), excluding lossy
    wire representations such as `Option<Option<T>>`, `Option<()>`, a raw
    `url::Url` (use an `http_url` domain), and arbitrary skipped-field structs
    at compile time. In-memory `distinct_by`
    domains work without any opt-in even when `serde` is enabled; generated
    codecs require `distinct_by(Item::key, wire_key_preserving)`, asserting
    that equal keys remain equal and distinct keys remain distinct after
    encoding and decoding under every supported format and feature set.
    Downstream crates round-tripping singleton or 1-ULP-tight `f64` domains
    through `serde_json` must enable `serde_json/float_roundtrip` so JSON float
    parsing does not shift a valid singleton by 1 ULP outside its domain
    bounds.

## Crate & Module Layout

```text
verin (root facade crate: `#![no_std]`, curated root + `verin::prelude`, MSRV 1.100.1)
├── crates/verin-core        (#![no_std] + alloc, #![forbid(unsafe_code)])
│   ├── kernel/              Layer 0: `Refined<T, P>` (`pub(in crate::kernel) fn from_proven`),
│   │                        `Value`, `ModelSeal`, `Predicate`, `Normalize`, `Implies`, `DomainType`
│   ├── primitive/           Layer 1: numeric, index, string, normalize, path, duration,
│   │                        collection, map, closed_set, total_map, report (atomic errors)
│   ├── composition/         Layer 1: `And`, `Or`, `Chain`, `Either`
│   ├── implies/             Layer 1: sealed compile-time-gated widening edges (`SealedImplies`)
│   ├── algebra/             Layer 2: self-hosted canonical `Schema` (`IntInterval`, `FloatInterval`,
│   │                        `Str`, `ClosedSet`, `Seq`, `Map`, `Empty`, `Opaque`, `CharSet`,
│   │                        `Schema::intersect`)
│   └── boundary/            Layer 4 (cannot call `from_proven`!): `serde`, `schemars`, `proptest`,
│                            `testing`, `float`, `decimal`, `date`, `url`, `uuid`, `pattern`, `unicode`
├── crates/verin-macros-impl Pure-Rust macro expansion library (100% unit/property/mutation tested)
├── crates/verin-macros      Layer 3 proc-macro facade (outside soundness TCB; cannot call `from_proven`!)
│                            `#[verin::domain]`, `#[verin::model]`, `#[verin::check]`,
│                            `#[verin::closed_set]`, `#[derive(verin::Value)]`, `verin::verus!`
└── xtask                    Self-hosted Rust automation crate using `verin` (`cargo xtask ...`)
```

## Deterministic Verification Gates

1. **Fast dev loop (`cargo xtask check`, `lint`, `test`, `examples`):**
    compiles and runs all 17 `examples/*.rs` plus workspace and `xtask` unit
    and integration tests.
1. **PR / milestone CI (`cargo xtask ci`, `coverage`, `verify`, `kani`,
    `consumers`):**
    - `#![forbid(unsafe_code)]` across every crate and `xtask`.
    - `100.00%` 4-axis LLVM-cov coverage (regions, functions, lines, branches)
      with **0** `#[coverage(off)]` annotations, validated from
      `cargo llvm-cov --json --summary-only` via `verin` domain types.
    - `verus_syn` / `syn` AST gate (`xtask/src/verify.rs`) verifying zero
      `#[coverage(...)]`, zero `unsafe`, zero `from_proven` outside `kernel/`,
      zero public `*Gate` exports, zero Verus soundness escapes, and exact
      65-site `TCB_MANIFEST` reconciliation.
    - `trybuild` compile-fail + `.stderr` golden snapshots pinning
      `#[diagnostic::on_unimplemented]` messages, invalid bounds, carrier
      mismatches, forbidden derives, and interior-mutability rejections
      (`Cell`/`RefCell`/`Mutex`/`Atomic*`).
    - 3-way `Schema` differential oracle asserting, for exact pure domains,
      `T::try_new(x).is_ok() == schema_denotes(T::schema(), x)` and
      `== jsonschema.is_valid(schemars, x)`. For conservative/opaque domains
      (Unicode or ASCII trimming, NFC, relative paths, non-ASCII byte
      envelopes, `Url`, `Decimal`, `Duration`, non-singleton date ranges, wide
      `i128` outward bounds, rounded rational float endpoints, and
      `distinct_by`), the exported JSON Schema is a sound superset of all
      valid canonical outputs. Plain (unannotated) model fields delegate to
      `schemars`' own schema, which remains a sound superset of valid canonical
      JSON-representable (finite) outputs (plain `f32`/`f64` non-finite values
      cannot serialize to JSON) but can accept payloads decoding refuses
      (integers 32 bits or wider without `maximum`, `f32` overflow values,
      extra keys on `Result` variants, and unannotated `BTreeMap` key length
      and integer bounds even inside wrappers) and emits only the object form
      of `Duration` (while Serde also accepts `[secs, nanos]`). Apply
      `len_entries` to a map field itself for Verin key projection; for unknown
      key alternatives or wide integer ranges this projection can still accept
      extra names. Callers still validate via `try_new` or `Deserialize`. For
      normalized domains, check ingress against an independent normalizer,
      canonical values against the carried predicate, and serialized outputs
      against the exported schema; verify both wire round trips separately
      (decoding a serialized value recovers it, and re-encoding accepted ingress
      yields its canonical form).
    - Counting-deserializer limit matrix asserting `<= MAX + 1` reads
      across every bounded rule and combinator, plus retaining at most
      `max_errors.max(1)` errors on `try_new_all_capped` (and up to 64 by
      default on `try_new_all`).
    - Kani CBMC bit-precise proofs (16 harnesses covering IEEE-754 floats,
      `Duration`, `Decimal`, `NaiveDate`, and RFC 9562 UUIDs).
    - Three downstream consumer fixtures: `tests/plain_consumer` (strict
      `clippy::restriction`, zero `vstd`, MSRV 1.100.1 checked),
      `tests/no_std_consumer` (`#![no_std]` + `alloc`, zero `vstd`), and
      `tests/verus_consumer` (`cargo-verus verify`, 0 auto-chosen trigger
      notes).
1. **Opt-in / scheduled deep checks:** `cargo xtask mutants`,
    `cargo xtask verus-mutants`, `cargo xtask rti` / `rti-all`, and
    `cargo xtask fuzz` / `skill-fuzz` (including proc-macro parser fuzzing).
