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
- **Zero `vstd` in plain builds:** Verified by `just consumers` checking
    `cargo tree` on `tests/plain_consumer`.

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
| `crates/verin-core/src/verus_proofs.rs` | `verifier::external_type_specification` (`ExIndexBelow`, `ExIndexGate`, `ExIndexOutOfRange`, `ExWithin`, `ExWithinGate`, `ExAtLeast`, `ExAtLeastGate`, `ExAtMost`, `ExAtMostGate`, `ExBelowMin`, `ExAboveMax`, `ExRangeError`) | Zero-sized predicate marker and atomic error type bridges |
| `crates/verin-core/src/verus_proofs.rs` | `verifier::external_body` (`ExWithinGate`, `ExAtLeastGate`, `ExAtMostGate`) | Zero-sized compile-time gate markers holding `PhantomData<fn() -> T>` |
| `crates/verin-macros-impl/src/verus_emit.rs` | `verifier::external_type_specification` (`ExDomainErr`, `ExModelErr`) | Macro-emitted bridge for each domain or model type's generated plain-Rust `*Error` enum |

## Verified Proof Inventory

1. **Kernel, Constructors & Helpers (`verin-core`):** `Refined::from_proven`,
    `as_inner`, `into_inner`, `weaken`, `const_try_new` for `IndexBelow<N>`,
    `Within`, `AtLeast`, `AtMost` across all 11 integer widths,
    `IndexBelow::get_from`, `checked_add`, `checked_sub`, and zero-TCB
    `bytes_eq` (`out == (lhs@ == rhs@)`).
1. **Algebraic & Widening Soundness (`verin-core/src/verus_proofs.rs`):**
    Soundness of all numeric, index, and duration widening edges;
    `Schema::intersect` soundness, commutativity, and idempotence; `CharSet`
    128-bit bitmap union/intersection bitvector soundness; `ToAsciiUppercase`
    and `ToAsciiLowercase` idempotence; executable ASCII character checks;
    `NormalRelativePath` root/control-byte safety; self-hosted
    `VerifiedIntInterval` (`min <= max` type invariant); and
    `VerifiedReportBudget` (`1 <= stored <= cap` type invariant).
1. **Downstream Consumer (`tests/verus_consumer`):** Automatic
    `#[verifier::type_invariant]`, verified `Clone` (for non-`Copy` types),
    and `View` (`@`) propagation for `#[verin::domain]` (`..=100`,
    `1024..=65535`, `1..`, `..=0`, `index_below(4)`, `widens_to(Port)`),
    `#[verin::closed_set]`, and `#[verin::model]` (`exec = ..., spec = ...`
    pre-construction verified invariants on `EditSpan`, `BoundedSpan`, and
    `BytePatch`), proving `apply_discount`, `bucket_total`, `widen_user_port`,
    `quote_cabin_fare`, `verified_domain_arithmetic`, `EditSpan::width`,
    `EditSpan::shift`, and `BytePatch::differs` with zero extra `requires`
    clauses.
