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
| `crates/verin-core/src/verus_proofs.rs` | `verifier::external_trait_specification` (`ExSealed`, `ExValue`, `ExGate`, `ExImplies`, `ExNumeric`) | Trait bridges for Layer 0–1 traits declared outside `verus!` |
| `crates/verin-core/src/verus_proofs.rs` | `verifier::external_type_specification` (`ExIndexBelow`, `ExIndexGate`, `ExIndexOutOfRange`, `ExWithin`, `ExWithinGate`, `ExAtLeast`, `ExAtLeastGate`, `ExAtMost`, `ExAtMostGate`, `ExBelowMin`, `ExAboveMax`, `ExRangeError`, `ExPathError`, `ExEither`, `ExAnd`, `ExStrRule`, `ExLenGate`, `ExLenEitherGate`, `ExNonEmptyGate`, `ExLenBytes`, `ExLenBytesEither`, `ExNonEmpty`, `ExNormalRelativePath`, `ExEachChar`, `ExCharOr`, `ExCharLiteral`, `ExAscii*`, `ExPrintableLineChar`, `ExByteLenError`, `ExEmptyError`, `ExInvalidCharError`, `ExLenItems`, `ExDistinct`, `ExLenError`, `ExDuplicateError`, `ExTotalMapError`) | Zero-sized predicate/gate marker and atomic error type bridges |
| `crates/verin-core/src/verus_proofs.rs` | `verifier::external_body` (`ExWithinGate`, `ExAtLeastGate`, `ExAtMostGate`, `ExAnd`, `ExStrRule`, `ExEachChar`, `ExCharOr`) | Zero-sized compile-time gate/combinator markers holding `PhantomData<fn() -> T>` |
| `crates/verin-macros-impl/src/verus_emit.rs` | `verifier::external_type_specification` (`ExDomainErr`, `ExModelErr`, `ExStrDomainErr`, `ExVecDomainErr`) | Macro-emitted bridge for each domain or model type's generated plain-Rust `*Error` enum |

## Verified Proof Inventory

1. **Kernel, Constructors & Helpers (`verin-core`):** `Refined::from_proven`,
    `as_inner`, `into_inner`, `weaken`, `const_try_new` for `IndexBelow<N>`,
    `Within`, `AtLeast`, `AtMost` across all 11 integer widths,
    `IndexBelow::get_from`, `checked_add`, `checked_sub`, zero-TCB `bytes_eq`
    (`out == (lhs@ == rhs@)`), and verified `verus_try_new` /
    `verus_try_push_*` / `verus_first` / `verus_last` / `verus_as_str` /
    `verus_clone*` kernel constructors for `String` (`VerusStrPred`) and
    `Vec<T>` (`LenItems`, `Distinct`, `And<LenItems, Distinct>`).
1. **Production `exec` Proofs (`verin-core`):**
    - `primitive::path::check_normal_relative_path_bytes`: complete bidirectional
      equivalence `out.is_ok() <==> spec_normal_relative_path(bytes@)` proving
      absence of empty paths, backslashes, control/DEL bytes, leading `/`,
      Windows drive prefixes, empty segments, `.` segments, and `..` traversal
      segments.
    - `algebra::schema::mask_range`: `by(bit_vector)` proof that every bit
      `b < 128` is set iff `start <= b <= end`.
    - `boundary::date::ymd_to_ce_days`: overflow-freedom across all `i32`/`u32`
      inputs, exact bidirectional calendar validity, epoch anchors, strict
      monotonicity (`lemma_ce_days_monotone`), and full inverse round-trip
      bijection (`lemma_ce_days_roundtrip` with `spec_ce_days_to_ymd`).
    - `verus_proofs::VerifiedTotalTable`: executable duplicate/missing-key
      rejection with pigeonhole cardinality proof (`len == count`) and O(1)
      panic-free lookup.
1. **Algebraic & Widening Soundness (`verin-core/src/verus_proofs.rs`):**
    Soundness of all numeric, index, and duration widening edges;
    `Schema::intersect` soundness, commutativity, and idempotence; `CharSet`
    128-bit bitmap union/intersection bitvector soundness; `ToAsciiUppercase`
    and `ToAsciiLowercase` idempotence; executable ASCII character checks;
    self-hosted `VerifiedIntInterval` (`min <= max` type invariant); and
    `VerifiedReportBudget` (`1 <= stored <= cap` type invariant).
1. **Downstream Consumer (`tests/verus_consumer`):** Automatic
    `#[verifier::type_invariant]`, verified `Clone` (for non-`Copy` types),
    and `View` (`@`) propagation for:
    - Numeric `#[verin::domain]` (`..=100`, `1024..=65535`, `1..`, `..=0`,
      `index_below(4)`, `widens_to(Port)`)
    - String / byte / path `#[verin::domain]` (`bytes(2..=4), each_char(...)`,
      `normal_relative_path` -> `FlightCode`, `SafeRelPath`)
    - Collection `#[verin::domain]` (`len(1..=4), distinct`, `len(1..=8)`,
      `distinct` -> `SmallIds`, `NonEmptyTags`, `UniqueNums`)
    - `#[verin::closed_set]` (`CabinClass`, `InternalStatus`)
    - `#[verin::model]` (`exec = ..., spec = ...` pre-construction verified
      invariants on `EditSpan`, `BoundedSpan`, and `BytePatch`)
    proving every downstream function with zero extra `requires` clauses.
    (Note: `core::time::Duration` is an opaque `#[verifier::external_body]`
    type in `vstd` without an `as_nanos` specification, so `Duration` domains
    keep sound nanosecond arithmetic proofs in `verus_proofs.rs` without adding
    forbidden `uninterp spec` axioms.)

## Additional Assurance Layers

- **Proof-Mutation Testing (`cargo-verus-mutants`):** Verified specs and
    `exec` implementations are audited against automated Verus proof mutations
    and redundancy checks (`drop-requires`, `dead-refusal`): 100.0% kill rate
    (0 survivors, 0 redundant `requires`) across `tests/verus_consumer` and the
    verified production `exec` proofs (`path.rs`, `date.rs`, `schema.rs`), and
    0 redundant `requires` across `verin-core`.
- **Coverage-Guided Fuzzing (`just fuzz` & `just skill-fuzz`):** LibFuzzer
    harnesses exercise streaming Serde deserialization (`fuzz_serde_streaming`),
    schema-intersection oracles (`fuzz_schema_oracle`), path/URL parsers
    (`fuzz_path_and_url`), proc-macro expansion panic-freedom across all five
    `verin-macros-impl` entrypoints (`fuzz_macros_no_panic`), and skill-prompt
    lowering (`fuzz-verin-to-rust`).
