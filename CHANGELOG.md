# Changelog

All notable changes to `verin` are documented in this file.

## [Unreleased]

### Added

- Layer 0 `#![no_std]` + `alloc` refinement kernel (`Refined<T, P>`,
    `pub(in crate::kernel) from_proven`, `Value`, `Predicate`, `Normalize`,
    `Implies`, `DomainType`, `Gate`) with `#![forbid(unsafe_code)]`.
- Numeric (`Within`, `AtLeast`, `AtMost`) and finite-index (`IndexBelow<N>`)
    predicates, exact atomic errors, compile-time width/bound gates, and
    zero-cost `widens_to` widening along sealed `Implies` edges.
- String ingress normalizers (`Trim`, `ToAsciiUppercase`, `ToAsciiLowercase`),
    pure string/path predicates (`LenChars`, `LenBytes`, `EachChar`,
    `PrintableLine`, `NormalRelativePath`), and zero-`unsafe` borrowed string
    views (`borrowed = FooRef`).
- `Duration` literal ranges (`250ms..=30s`, `..=5m`), `#[verin::closed_set]`,
    and total `TotalMap<K, V>`.
- Collection predicates (`LenItems`, `LenEntries`, `Distinct`, `DistinctBy`,
    `NonEmptyVec` `.first()`/`.last()`/`try_push`), `chrono` date ranges,
    bounded non-empty `ValidationReport`, and `#[verin::model]` with
    `#[verin::check(...)]` cross-field invariants.
- Quarantined foreign boundary carriers (`Finite`, `FloatInRange`,
    `DecimalInRange`, `DecimalMaxScale`, `HttpUrl`, `MatchesRegex`,
    `NormalizeNfc`/`IsNfc`).
- DoS-capped streaming `serde` integration with mandatory `CapPolicy` and
    strict `#[verin::model]` deserialization.
- Self-hosted `Schema` algebra, 128-bit ASCII `CharSet`, `schemars 0.8`
    OpenAPI export, and constructive `proptest` / `verin::testing`.
- Optional Verus formal verification (`verin-core` proofs, `verin::verus!`,
    automatic `#[verifier::type_invariant]` / `View` emission, audited TCB
    manifest in `docs/verification.md`) with zero `vstd` in plain Cargo builds.
- 16 runnable examples, 4-axis 100.00% coverage gate (`regions`, `functions`,
    `lines`, `branches`), `README.md`, `skills/verin/SKILL.md`, `llms.txt`, `llms-full.txt`,
    and twin downstream consumers (`plain_consumer`, `verus_consumer`).
