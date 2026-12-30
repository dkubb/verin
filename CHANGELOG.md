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
- Size-limited streaming `serde` integration with mandatory `CapPolicy` and
    strict `#[verin::model]` deserialization.
- General `LabeledDeserializer` propagation inside `#[verin::model]` so field
    labels survive arbitrary nested maps, containers, and third-party
    `Deserialize` types with linear stack and forwarding depth, without
    altering native Serde syntax, EOF, streaming leaf position, or structural
    (`invalid_type`, `invalid_value`, `invalid_length`, `unknown_variant`)
    error categories. Note: custom errors (`D::Error::custom`) and struct field
    errors (`missing_field`, `duplicate_field`, `unknown_field`) returned by
    plain third-party `Deserialize` fields inside `#[verin::model]` now also
    carry the enclosing field-label prefix (`field` + field name) for formats
    whose `de::Error::custom` retains message text (or applies
    `str::escape_default`). When a format rewrites `custom()` text in some
    other way, the underlying format's error comes back unchanged and without a
    label (and if that error includes its own rendering of the internal tag,
    such as NUL written as `\0`, that rendering can reach the user); tag-like
    text placed immediately before a real tag (`\0__verin_c1` right before
    `\0__verin_c0\0`) can also be misread as tag 1 using tag 0's opening NUL as
    its closing NUL (returning the format error unchanged if slot 1 is empty, or
    the wrong seed error if both slots are full). With `#[serde(flatten)]` or
    `#[serde(untagged)]`, Serde buffers input so leaf columns are not preserved
    and an untagged enum's final custom error carries the field label.
- Self-hosted `Schema` algebra, 128-bit ASCII `CharSet`, `schemars 1.2`
    OpenAPI export, and constructive `proptest` / `verin::testing`.
- Optional Verus formal verification (`verin-core` proofs, `verin::verus!`,
    automatic `#[verifier::type_invariant]` / `View` emission, audited TCB
    manifest in [`docs/verification.md`](docs/verification.md)) with zero `vstd`
    in plain and `no_std` builds, plus 16 Kani CBMC harnesses, `verus-mutants`,
    and `cargo-fuzz` differential harnesses.
- `Schema::Float32Interval` and the `opaque` field of `Schema::ClosedSet`
    (breaking for exhaustive `Schema` matches and `ClosedSet` patterns or
    constructors: add a `Float32Interval` arm or `_`, add `..` to patterns, and
    set `opaque: false` for exact variant lists or `true` when further
    constrained).
- `Value` implementations for `core::net` address types (`IpAddr`, `Ipv4Addr`,
    `Ipv6Addr`, `SocketAddr`, `SocketAddrV4`, `SocketAddrV6`), with
    wire-injective and JSON-uniqueness markers on `IpAddr`, `Ipv4Addr`,
    `Ipv6Addr`, and `SocketAddrV4` while `SocketAddrV6` and `SocketAddr` remain
    excluded from `WireInjective`.
- Self-hosted `xtask` automation crate using `verin` (JSON 4-axis 100.00%
    coverage gate, `verus_syn`/`syn` AST verifier, shellcheck/shfmt linter,
    example runner, and `llms-full.txt` generator), 17 runnable examples,
    `README.md`, `skills/verin/SKILL.md`, `llms.txt`, `llms-full.txt`, and
    three downstream consumers (`plain_consumer`, `no_std_consumer`,
    `verus_consumer`).

### Changed

- `verin::Value` is now sealed behind `#[doc(hidden)]` macro-only supertrait
    `verin::__private::ValueSeal` so ordinary hand-written `impl verin::Value`
    blocks fail at compile time and direct callers to `#[derive(verin::Value)]`
    (do not implement `verin::__private::ValueSeal` manually; doing so for an
    interior-mutable type breaks `Value`'s no-interior-mutability contract under
    `#![forbid(unsafe_code)]`).
- `#[verin::domain]` const bounds now reject glob imports (`use ...::*;`) beside
    `Self` so a glob cannot silently shadow the domain type; import the needed
    names explicitly instead.
- `verin::verus!` now rejects deprecated `ghost` and `tracked` field modifiers
    on exec structs and enums at compile time instead of stripping them (use
    `Ghost<T>` / `Tracked<T>` fields or a `ghost struct` / `ghost enum`).
- `verin::verus!` now rejects Verus `&&&`, `|||`, and infix `matches` in exec
    code at compile time (including Rust expressions written as `&&&x`,
    `a &&&b`, and `|||x| ...`, which Verus also rejects; use `&&`, `||`,
    `& & &x`, `|| |x| ...`, and `core::matches!(...)` / `if let` instead).
- `verin::verus!` now treats unqualified `Ghost(...)` and `Tracked(...)` calls
    and irrefutable binding patterns as the Verus wrapper types under plain
    Cargo (erasing calls to `::assume_new()` and patterns to `Ghost { .. }` /
    `Tracked { .. }`). To match or bind a user-defined variant with those names,
    qualify it with its type path (such as `Kind::Ghost(x)`).
- `FloatRangeError::BelowMin` and `FloatRangeError::AboveMax` now include
    `bound: f64` (the declared bound rounded to nearest-even `f64`) and
    `effective_f32: Option<f32>` (breaking for exhaustive struct patterns or
    constructors on those variants: bind the new fields or add `..`), and
    `Display` prints both the bound and any inward-rounded `f32` endpoint.
    Generated `#[verin::domain]` float error `Display` text (including Serde
    errors) now formats through `FloatRangeError`.

### Fixed

- Enabling `serde` alongside `chrono`, `decimal`, `url`, or `uuid` now
    activates carrier `serde` support automatically via Cargo weak dependency
    features, keeping `chrono-serde`, `decimal-serde`, `url-serde`, and
    `uuid-serde` as convenience aliases so feature unification never drops
    carrier, model, or alias-range `Serialize`/`Deserialize` impls.
- `DecimalMaxScale` now validates `value.normalize().scale()` instead of raw
    trailing-zero `Decimal::scale()`, so numerically equivalent decimals such as
    `1.23` and `1.230` receive the same validation decision and
    `DecimalScaleError::actual` reports the normalized scale.
- `serde`-emitting `#[verin::model]` structs (including nested containers) and
    `#[verin::domain]` collections now reject non-JSON-encodable `BTreeMap` key
    types (such as `Option`, tuples, `Vec`, arrays, sets, maps, `Result`, `()`,
    `Duration`, and `#[verin::model]`) at compile time across all Cargo feature
    sets instead of failing at runtime in `serde_json` with
    `"key must be a string"`; opt out with `no_serde`, `manual_serde`, or
    inactive `serde_cfg(...)`.
