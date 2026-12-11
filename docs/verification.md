# `verin` Verification Architecture & TCB Manifest

This document is the canonical audit ledger for every Verus Trusted Computing
Base (TCB) directive in `verin`. Every `external_body`,
`external_type_specification`, and `external_trait_specification` site is
mechanically audited by `scripts/verify.rs`.

## Non-Negotiable Rules

- **Zero `admit()` / `assume()`:** Forbidden everywhere in `src/` and `crates/`.
- **Zero `uninterp`:** Forbidden everywhere in `src/` and `crates/`.
- **Zero `unsafe`:** `#![forbid(unsafe_code)]` across every crate.
- **Zero `#[coverage(off)]`:** Enforced across all 4 axes (`regions`,
    `functions`, `lines`, `branches`) by `scripts/check-coverage`.
- **Zero auto-chosen trigger notes:** Enforced by `just verus`.
- **Zero `vstd` in plain and `no_std` builds:** Verified by `just consumers`
    checking `cargo tree` on `tests/plain_consumer` and `tests/no_std_consumer`.

## Downstream Verus Setup

Downstream crates that run `cargo-verus verify` must enable the `verus` feature
on `verin` (`verin = { ..., features = ["verus"] }`) and pin a `vstd` release
matching their `verus` toolchain (`verin-core` accepts `vstd >= 0.0.0-2026-11-01-0000`
so downstream crates control the exact `vstd` pin). If a downstream crate runs
`cargo-verus` without `verin/verus`, `verin-core` emits an explicit
`compile_error!` directing the user to enable the `verus` feature.

## Audited TCB Site Manifest

Only the files below may contain Verus TCB bridge attributes (enforced by
`scripts/verify.rs`):

| File | Directive | Purpose |
| --- | --- | --- |
| `crates/verin-core/src/kernel/carrier.rs` | `verifier::external_body` (`PredMarker`, `PredMarker::new`, `PredMarker::clone`) | Zero-sized `PhantomData<fn() -> P>` marker bridging function-pointer variance into `#[repr(transparent)] Refined<T, P>` |
| `crates/verin-core/src/kernel/traits.rs` | `verifier::external_body` (`force_gate`) | Compile-time-only const evaluation of `Gate::VALID` (`let () = G::VALID`) |
| `crates/verin-core/src/verus_proofs.rs` | `verifier::external_trait_specification` (`ExSealed`, `ExSealedImplies`, `ExValue`, `ExGate`, `ExImplies`, `ExNumeric`) | Trait bridges for Layer 0–1 traits declared outside `verus!` |
| `crates/verin-core/src/verus_proofs.rs` | `verifier::external_type_specification` (`ExIndexBelow`, `ExIndexGate`, `ExIndexOutOfRange`, `ExWithin`, `ExWithinGate`, `ExAtLeast`, `ExAtLeastGate`, `ExAtMost`, `ExAtMostGate`, `ExBelowMin`, `ExAboveMax`, `ExRangeError`, `ExPathError`, `ExEither`, `ExAnd`, `ExStrRule`, `ExLenGate`, `ExLenEitherGate`, `ExNonEmptyGate`, `ExLenBytes`, `ExLenBytesEither`, `ExLenChars`, `ExNonEmpty`, `ExNormalRelativePath`, `ExEachChar`, `ExCharOr`, `ExAsciiByte`, `ExAscii*`, `ExPrintableLineChar`, `ExByteLenError`, `ExCharLenError`, `ExEmptyError`, `ExInvalidCharError`, `ExLenItems`, `ExLenEntries`, `ExDistinct`, `ExLenError`, `ExDuplicateError`, `ExTotalMapError`) | Zero-sized predicate/gate marker and atomic error type bridges |
| `crates/verin-core/src/verus_proofs.rs` | `verifier::external_body` (`ExWithinGate`, `ExAtLeastGate`, `ExAtMostGate`, `ExAnd`, `ExStrRule`, `ExEachChar`, `ExCharOr`) | Zero-sized compile-time gate/combinator markers holding `PhantomData<fn() -> T>` |
| `crates/verin-macros-impl/src/verus_emit.rs` | `verifier::external_type_specification` (`ExDomainErr`, `ExModelErr`, `ExStrDomainErr`, `ExVecDomainErr`, `ExMapDomainErr`) | Macro-emitted bridge for each domain or model type's generated plain-Rust `*Error` enum |

## Verified Proof Inventory

1. **Kernel, Constructors & Helpers (`verin-core`):** `Refined::from_proven`,
    `as_inner`, `into_inner`, `weaken`, `const_try_new` for `IndexBelow<N>`,
    `Within`, `AtLeast`, `AtMost` across all 11 integer widths,
    `IndexBelow::get_from`, `set_in`, `checked_add`, `checked_sub`, zero-TCB
    `bytes_eq` (`out == (lhs@ == rhs@)`), and verified `verus_try_new` /
    `verus_try_new_ref` / `verus_try_push_*` / `verus_first` / `verus_last` /
    `verus_as_str` / `verus_as_str_ref` / `verus_as_str_refined` /
    `verus_clone*` / `verus_len` / `verus_is_empty` kernel constructors for
    `String` / `&str` (`VerusStrPred` including `LenChars`), `Vec<T>`
    (`LenItems`, `Distinct`, `And<LenItems, Distinct>`), and `BTreeMap<K, V>`
    (`LenEntries`).
1. **Production `exec` Proofs (`verin-core`):**
    - `primitive::path::check_normal_relative_path_bytes`: complete bidirectional
      equivalence `out.is_ok() <==> spec_normal_relative_path(bytes@)` proving
      absence of empty paths, backslashes, control/DEL bytes, leading `/`,
      Windows drive prefixes, empty segments, `.` segments, and `..` traversal
      segments.
    - `algebra::schema`: `mask_range`, `CharSet` methods (`literal`, `union`,
      `intersect`, `is_empty`, `contains`, `ascii_chars`) proved
      `by(bit_vector)`, plus `min_opt`, `intersect_int_interval`, and
      `intersect_usize_bounds` proved sound and well-formedness-preserving
      directly on the real `exec` code.
    - `boundary::date::ymd_to_ce_days`: overflow-freedom across all `i32`/`u32`
      inputs, exact bidirectional calendar validity, epoch anchors, strict
      monotonicity (`lemma_ce_days_monotone`), and full inverse round-trip
      bijection (`lemma_ce_days_roundtrip` with `spec_ce_days_to_ymd`), reused
      directly at proc-macro compile time by `verin-macros-impl`.
    - `primitive::report`: `ValidationReport<E>` (`#[verifier::type_invariant]`
      `errors@.len() >= 1`, verified `Clone`) and `ValidationCollector<E>`
      (self-hosting `Refined<usize, AtLeast<1>>`, proving bounded capacity,
      truncation semantics, and non-empty report emission).
    - `primitive::normalize`: verified `exec` ASCII uppercase, ASCII lowercase,
      and ASCII whitespace trimming on byte slices and full UTF-8 `String`s,
      with idempotence proofs.
    - `primitive::total_map`: `TotalMap<K: VerusClosedSet, V>` with
      `#[verifier::type_invariant]` `values@.len() == K::spec_count()`,
      executable duplicate/missing-key rejection with pigeonhole cardinality
      proof (`verus_try_from_pairs`), and O(1) panic-free `get`.
1. **Algebraic & Widening Soundness (`verin-core/src/verus_proofs.rs`):**
    Soundness of all numeric, index, and duration widening edges, plus
    `Schema::intersect` soundness, commutativity, and idempotence verified
    directly against the real `CharSet`, `ValidationCollector`, `normalize`,
    and `intersect_int_interval` implementations.
1. **Downstream Consumer (`tests/verus_consumer`):** Automatic
    `#[verifier::type_invariant]`, verified `Clone` (for non-`Copy` types),
    and `View` (`@`) propagation for:
    - Numeric `#[verin::domain]` (`..=100`, `1024..=65535`, `1..`, `..=0`,
      `index_below(4)` with `get_from`/`set_in`, verified `const_new::<N>()`,
      single-target `widens_to(Port)` and multi-target
      `widens_to(Port, UserPort)`)
    - String / byte / char / path `#[verin::domain]` (`bytes(2..=4)`,
      `chars(2..=8)`, `each_char(...)`, ASCII character literals via
      `AsciiByte<B>`, `borrowed = FooRef`, `normalize(trim_ascii)`,
      `normalize(ascii_uppercase)`, `normalize(ascii_lowercase)`,
      `normal_relative_path` -> `FlightCode` / `FlightCodeRef`, `DisplayLabel`,
      `SafeRelPath`, `SlugCode`, `NormalizedCode`)
    - Collection `#[verin::domain]` (`Vec<T>`: `len(1..=4), distinct`,
      `len(1..=8)`, `distinct`; `BTreeMap<K, V>`: `len_entries(1..=4)` with
      verified `Clone` -> `SmallIds`, `NonEmptyTags`, `UniqueNums`, `SmallMap`)
    - `#[verin::closed_set]` (`CabinClass`, `InternalStatus`): `VerusClosedSet`,
      auto-generated index bijection, wire-byte injectivity, wire round-trip
      bijection proofs, and `TotalMap<CabinClass, u32>` panic-free lookup
    - `#[verin::model]` (Verus-eligible field constraints and/or
      `exec = ..., spec = ...` cross-field verified invariants with `try_new`,
      `try_new_all`, and `try_new_all_capped` on `EditSpan`, `BoundedSpan`,
      `BytePatch`, `VerifiedRecord`, and `BoundedWindow`)
    proving every downstream function with zero extra `requires` clauses.
    (Note: `core::time::Duration` is an opaque `#[verifier::external_body]`
    type in `vstd` without an `as_nanos` specification, so `Duration` and
    IEEE-754 floating-point domains are verified bit-precisely with Kani CBMC
    instead of adding forbidden `uninterp spec` axioms.)

## Additional Assurance Layers

- **Kani Bounded Model Checking (`just kani`):** Bit-precise CBMC proofs in
    `crates/verin-core/src/kani_proofs.rs` verify `Finite::check`,
    `FloatInRange::check`, `DurationInRange`, `DurationAtLeast`, and
    `DurationAtMost` across all IEEE-754 `f32`/`f64` bit patterns (quiet and
    signaling `NaN`, `-0.0`, `+0.0`, subnormals, `±∞`) and all `(u64, u32)`
    `Duration` values with zero assumptions.
- **Proof-Mutation Testing (`just verus-mutants`):** Configured via
    `.verus-mutants.toml`, auditing verified specs and `exec` implementations
    against automated Verus proof mutations and redundancy checks
    (`drop-requires`, `dead-refusal`): 100.0% kill rate (0 survivors) across
    `tests/verus_consumer` (21/21) and the verified production `exec` proofs.
- **Per-Function Isolation (`just rti`):** Verifies via `rust-test-isolator`
    that every public function achieves 100% 4-axis coverage independently
    under its own unit tests and its own property tests.
- **Coverage-Guided Fuzzing (`just fuzz` & `just skill-fuzz`):** LibFuzzer
    harnesses exercise streaming Serde deserialization (`fuzz_serde_streaming`),
    schema-intersection oracles (`fuzz_schema_oracle`), path/URL parsers
    (`fuzz_path_and_url`), proc-macro expansion panic-freedom across all five
    `verin-macros-impl` entrypoints (`fuzz_macros_no_panic`), and skill-prompt
    lowering (`fuzz-verin-to-rust`).
