# Changelog

All notable changes to `verin` are documented in this file.

## [Unreleased]

### Added

- Layer 0 `#![no_std]` + `alloc` refinement kernel (`Refined<T, P>`,
    `pub(in crate::kernel) from_proven`, `Value`, `ModelSeal`, `Predicate`,
    `Normalize`, `Implies`, `DomainType`, `Gate`) with `#![forbid(unsafe_code)]`.
- Numeric (`Within`, `AtLeast`, `AtMost`) and finite-index (`IndexBelow<N>`)
    predicates, exact atomic errors, compile-time width/bound gates, and
    zero-cost `widens_to` widening along sealed `Implies` edges.
- String ingress normalizers (`Trim`, `TrimAscii`, `ToAsciiUppercase`,
    `ToAsciiLowercase`), pure string/path predicates (`LenChars`, `LenBytes`,
    `LenBytesEither`, `EachChar`, `PrintableLine`, `NormalRelativePath`), and
    zero-`unsafe` borrowed string views (`borrowed = FooRef`).
- `Duration` literal ranges (`250ms..=30s`, `..=5m`), `#[verin::closed_set]`,
    and total `TotalMap<K, V>`.
- Collection predicates (`LenItems`, `LenEntries`, `Distinct`, `DistinctBy`,
    `NonEmptyVec` `.first()`/`.last()`/`try_push` with unwind rollback),
    `chrono` date ranges, bounded non-empty `ValidationReport`, and
    `#[verin::model]` with `#[verin::check(...)]` cross-field invariants.
- Quarantined foreign boundary carriers (`Finite`, `FloatInRange`,
    `DecimalInRange`, `DecimalMaxScale`, `HttpUrl`, RFC 9562 `UuidVersion<V>`
    for v1/v3/v4/v5/v6/v7/v8, `MatchesRegex`, `NormalizeNfc`/`IsNfc`).
- DoS-capped streaming `serde` integration with mandatory `CapPolicy` and
    strict `#[verin::model]` deserialization.
- Self-hosted `Schema` algebra, 128-bit ASCII `CharSet`, `schemars 1.2`
    OpenAPI export, and constructive `proptest` / `verin::testing`.
- Optional Verus formal verification (`verin-core` proofs, `verin::verus!`,
    automatic `#[verifier::type_invariant]` / `View` emission, 69-site audited
    TCB manifest in `docs/verification.md`) with zero `vstd` in plain and
    `no_std` builds, plus 16 Kani CBMC harnesses, `verus-mutants`, and
    `cargo-fuzz` differential harnesses.
- `Schema::Float32Interval` and the `opaque` field of `Schema::ClosedSet`
    (breaking for exhaustive `Schema` matches and `ClosedSet` patterns or
    constructors: add a `Float32Interval` arm or `_`, add `..` to patterns, and
    set `opaque: false` for exact variant lists or `true` when further
    constrained).
- Self-hosted `xtask` automation crate using `verin` (JSON 4-axis 100.00%
    coverage gate, `verus_syn`/`syn` AST verifier, shellcheck/shfmt linter,
    example runner, and `llms-full.txt` generator), 17 runnable examples,
    `README.md`, `skills/verin/SKILL.md`, `llms.txt`, `llms-full.txt`, and
    three downstream consumers (`plain_consumer`, `no_std_consumer`,
    `verus_consumer`).
