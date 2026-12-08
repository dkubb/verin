# `verin` Architecture & Design Specification

`verin` is a `#![no_std]` + `alloc`, `#![forbid(unsafe_code)]` Rust
library for parse-don't-validate refinement types. Untrusted inputs cross a
single audited construction boundary (`try_new` or gated wire/DB/CLI decoding)
against domain invariants; downstream code receives a zero-cost
`#[repr(transparent)]` type whose invariant is enforced in ordinary stable Rust
and automatically carried as a `#[verifier::type_invariant]` under Verus.

## Core Design Principles

1. **Nominal domain types are first-class.**
   `#[verin::domain(...)]`, `#[verin::model]`, `#[verin::invariant]`, and
   `#[verin::closed_set]` operate on native Rust structs and enums with private
   fields. `Refined<T, R>` remains the minimal Layer 0 kernel underneath.
1. **Single audited construction boundary enforced by Rust visibility.**
   `Refined::from_proven` is `pub(in crate::kernel)` inside `verin-core`. Neither
   Layer 1–2 modules, Layer 4 boundary adapters (`serde`, `schemars`,
   `proptest`, `float`, `decimal`, `chrono`, `url`, `regex`), nor `verin-macros`
   proc-macro expansions can call `from_proven`—enforced directly by `rustc`.
1. **Zero `#[coverage(off)]`, zero `unreachable` panic traps.**
   Every primitive predicate has an exact, minimal atomic error type with no
   unrelated variants. Composed domain types flatten only the reachable failure
   modes into a flat domain error enum. Plain-`rustc` consumers never list
   `unreachable` error arms and never carry unverified runtime panic
   obligations.
1. **Strict separation of ingress normalization and pure invariants.**
   `Predicate<T>` (`fn check(&T) -> Result<(), Self::Error>`) is always pure,
   always idempotent (`carried == adm`), and order-independent under
   conjunction. `Normalize<T>` (`fn normalize(raw: T) -> T`) runs once at the
   ingress boundary before checking the carried predicate, adding its
   idempotent postcondition (e.g. `Trimmed`, `AsciiUpper`) to the carried
   invariant. Invalid pipeline orders become unrepresentable, and constructive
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
1. **Invisible Verus plumbing in plain Rust.**
   Plain-Rust consumers see idiomatic Rust (`#[derive(verin::Value)]` for the
   no-interior-mutability contract, `FromStr`, `Borrow<str>`, `serde`,
   `schemars`, `proptest`) with zero Verus terminology. Under
   `cfg(verus_only)` (or `#[verin::verus]`), `Value` adds `Model + StableModel`
   and every domain type emits its `#[verifier::type_invariant]` automatically.

## Crate & Module Layout

```text
verin (root facade crate: `#![no_std]`, curated root + `verin::prelude`, MSRV-pinned)
├── crates/verin-core     (#![no_std] + alloc, #![forbid(unsafe_code)])
│   ├── kernel/        Layer 0: `Refined<T, R>` (`pub(in crate::kernel) fn from_proven`),
│   │                  `Value`, `Predicate`, `Normalize`, `Rule`, `Implies`, `DomainType`
│   ├── primitive/     Layer 1: numeric, index, string, normalize, path, duration,
│   │                  collection, map, closed_set, total_map (atomic errors)
│   ├── composition/   Layer 1: `And`, `Or`, `Normalized`, `Either`
│   ├── implies/       Layer 1: sealed compile-time-gated widening edges
│   ├── algebra/       Layer 2: self-hosted canonical `Schema` (`IntInterval`,
│   │                  `FloatInterval`, `DecimalInterval`, `StrSchema`, `CharSet`,
│   │                  `LenBound`, `Schema::Empty`, `Schema::intersect`)
│   └── boundary/      Layer 4 (cannot call `from_proven`!): `serde`, `schemars`,
│                      `proptest`, `testing`, `float`, `decimal`, `chrono`,
│                      `url`, `regex`, `unicode`
└── crates/verin-macros   Layer 3 proc-macro crate (outside soundness TCB; cannot call `from_proven`!)
                       `#[verin::domain]`, `#[verin::model]`, `#[verin::invariant]`,
                       `#[verin::closed_set]`, `#[derive(verin::Value)]`, `#[verin::verus]`
```

## Deterministic Verification Gates

1. **Fast dev loop (`just check`, `just lint`, `just test`, `just examples`):**
   compiles and runs all enabled `examples/*.rs` plus unit/integration tests.
1. **PR / milestone CI (`just ci`, `just coverage`, `just verify`):**
    - `#![forbid(unsafe_code)]` across every crate.
    - `100.00%` 4-axis LLVM-cov coverage (regions, functions, lines, branches)
      with **0** `#[coverage(off)]` annotations.
    - `verus_syn` / `syn` AST gate verifying layer acyclicity, zero
      `unwrap`/`expect`/`panic!` in library exec code, zero `from_proven`
      outside `kernel/`, and exact `TCB_MANIFEST` reconciliation.
    - `trybuild` compile-fail + `.stderr` golden snapshots pinning
      `#[diagnostic::on_unimplemented]` messages, invalid bounds, and
      interior-mutability rejections (`Cell`/`RefCell`/`Mutex`/`Atomic*`).
    - 3-way `Schema` differential oracle asserting
      `T::try_new(x).is_ok() == schema_denotes(T::schema(), x)` and
      `== jsonschema.is_valid(schemars, x)`.
    - Adversarial counting-deserializer matrix asserting `<= MAX + 1` reads
      across every bounded rule and combinator, plus `<= MAX_ERRORS` on
      `try_new_all`.
    - Twin downstream consumer fixtures: `tests/plain_consumer` (zero `vstd`,
      MSRV-checked) and `tests/verus_consumer` (`cargo verus verify`, 0
      auto-chosen trigger notes).
1. **Opt-in / scheduled deep checks:** `cargo-mutants`, `cargo-fuzz` (including
   proc-macro parser fuzzing), and Kani TCB harnesses.
