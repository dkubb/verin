# `verin` Verification Architecture & TCB Manifest

This document is the canonical audit ledger for every Verus Trusted Computing
Base (TCB) directive in `verin`. Every `external_body`,
`external_type_specification`, and `external_trait_specification` site is
mechanically audited by `xtask/src/verify.rs` (`cargo xtask verify`).

## Non-Negotiable Rules

- **Zero Verus soundness escapes:** `admit()`, `assume()`, `assume_()`,
    `assume_specification`, `uninterp`, `axiom fn`, `fndecl!`, `verus_verify`,
    `exec_spec_unverified`, `inline_air_stmt`, bodiless non-trait `spec fn`,
    and forbidden `verifier::*` directives (`external`, `external_derive`,
    `external_fn_specification`, `external_trait_extension`,
    `assume_termination`, `exec_allows_no_decreases_clause`) are forbidden
    everywhere in `src/`, `crates/`, consumer fixtures, and `xtask/src/`.
- **Zero `unsafe`:** `#![forbid(unsafe_code)]` across every crate and `xtask`.
- **Zero `#[coverage(off)]`:** Enforced across all 4 axes (`regions`,
    `functions`, `lines`, `branches`) by `cargo xtask coverage` (parsing
    `cargo llvm-cov --json --summary-only` via `verin` domain types).
- **Zero auto-chosen trigger notes:** Enforced by `cargo xtask verus`.
- **Zero `vstd` without the `verus` feature:** Verified by
    `cargo xtask plain-consumers` checking `cargo tree` on
    `tests/plain_consumer` and `tests/no_std_consumer`.

## Downstream Verus Setup

Downstream crates that run `cargo-verus verify` must enable the `verus` feature
on `verin` (`verin = { ..., features = ["verus"] }`) and pin a `vstd` release
matching their `verus` toolchain (`verin-core` accepts
`vstd >= 0.0.0-2026-11-01-0000` so downstream crates control the exact `vstd`
pin). If a downstream crate runs `cargo-verus` without `verin/verus`,
`verin-core` emits an explicit `compile_error!` directing the user to enable
the `verus` feature.

## Audited TCB Site Manifest (67 Pinned Sites)

Only the files below may contain Verus TCB bridge attributes, pinned by exact
`(file, directive, count)` in `xtask/src/verify.rs`
(`3 + 1 + 7 + 6 + 47 + 1 + 2 = 67` total sites):

| File | Directive | Count | Purpose |
| --- | --- | --- | --- |
| `crates/verin-core/src/kernel/carrier.rs` | `verifier::external_body` (`PredMarker`, `PredMarker::new`, `PredMarker::clone`) | 3 | Zero-sized `PhantomData<fn(P) -> P>` invariant marker bridging `(T, P)` invariance into `#[repr(transparent)] Refined<T, P>` and `K` invariance into `TotalMap<K, V>` |
| `crates/verin-core/src/kernel/traits.rs` | `verifier::external_body` (`force_gate`) | 1 | Compile-time-only const evaluation of `Gate::VALID` (`let () = G::VALID`) |
| `crates/verin-core/src/verus_proofs.rs` | `verifier::external_body` (`ExWithinGate`, `ExAtLeastGate`, `ExAtMostGate`, `ExAnd`, `ExStrRule`, `ExEachChar`, `ExCharOr`) | 7 | Zero-sized compile-time gate/combinator markers holding `PhantomData<fn() -> T>` |
| `crates/verin-core/src/verus_proofs.rs` | `verifier::external_trait_specification` (`ExSealed`, `ExSealedImplies`, `ExValue`, `ExGate`, `ExImplies`, `ExNumeric`) | 6 | Trait bridges for Layer 0–1 traits declared outside `verus!` |
| `crates/verin-core/src/verus_proofs.rs` | `verifier::external_type_specification` (`ExIndexBelow`, `ExIndexGate`, `ExIndexOutOfRange`, `ExWithin`, `ExWithinGate`, `ExAtLeast`, `ExAtLeastGate`, `ExAtMost`, `ExAtMostGate`, `ExBelowMin`, `ExAboveMax`, `ExRangeError`, `ExPathError`, `ExEither`, `ExAnd`, `ExStrRule`, `ExLenGate`, `ExLenEitherGate`, `ExNonEmptyGate`, `ExLenBytes`, `ExLenBytesEither`, `ExLenChars`, `ExNonEmpty`, `ExNormalRelativePath`, `ExEachChar`, `ExCharOr`, `ExAsciiByte`, `ExAscii*`, `ExPrintableLineChar`, `ExByteLenError`, `ExCharLenError`, `ExEmptyError`, `ExInvalidCharError`, `ExLenItems`, `ExLenEntries`, `ExDistinct`, `ExLenError`, `ExDuplicateError`, `ExTotalMapError`) | 47 | Zero-sized predicate/gate marker and atomic error type bridges |
| `crates/verin-macros-impl/src/verus_emit.rs` | `verifier::external_body` (`emit_opaque_ex_type_spec`) | 1 | Opaque private-field marker on macro-emitted bridges for plain-Rust fallback domains and models |
| `crates/verin-macros-impl/src/verus_emit.rs` | `verifier::external_type_specification` (`emit_ex_type_spec`, `emit_opaque_ex_type_spec`) | 2 | Isolated macro-emitted bridges for generated `*Error` enums and plain-Rust fallback domains/models |

## Non-Attribute Trust Boundaries

Beyond the 67 audited Verus bridge attributes above, two code-generation and
compilation boundaries are part of the end-to-end trust model because plain
Cargo builds (including `--features verus` without `cargo-verus`) compile
different tokens from the tokens Verus verifies:

1. **`verin::verus!` plain-Rust eraser
    (`crates/verin-macros-impl/src/verus_attr.rs`):** Under `cargo-verus`
    (`cfg(verus_keep_ghost)`), `verin::verus!` forwards the original tokens
    unchanged to `vstd::prelude::verus!`. Under plain Cargo, the proc-macro
    strips specification clauses, loop clauses, ghost items, `proof { ... }`
    blocks, and ghost directives (`assert`, `assume`, `reveal`, `hide`,
    `broadcast use`, `let ghost`/`let tracked`, `Ghost`/`Tracked` wrappers),
    and lowers `spec_fn(...)` types. Any mismatch where the eraser drops an
    executable effect that Verus keeps—or keeps a ghost effect that Verus
    erases—would break proof-to-runtime correspondence. Parity against native
    `vstd::prelude::verus!` (including runtime behavior and compiler
    diagnostics) is tested continuously by `tests/verus_parity.rs` and
    `crates/verin-macros-impl/src/verus_attr.rs`.
1. **Cfg-split plain/Verus twin bodies (`verin-core` and
    `verin-macros-impl`):** Many core types and helpers exist as twin
    implementations: a Verus body under `cfg(all(feature = "verus",
    verus_keep_ghost))` and a plain-Rust twin under `cfg(not(all(feature =
    "verus", verus_keep_ghost)))` (for example `algebra::schema`,
    `boundary::date`, `boundary::uuid`, `primitive::path`,
    `primitive::normalize`, `primitive::report`, `primitive::total_map`, and
    `kernel/const_ctor.rs`). Likewise, `#[verin::domain]`,
    `#[verin::closed_set]`, and `#[verin::model]` emit a
    `__verin_if_not_verus!` plain implementation alongside a
    `__verin_if_verus!` verified implementation. Verus proves postconditions on
    the `verus_keep_ghost` side, while deployed binaries run the plain twin, so
    each twin pair relies on manual audit, differential/property testing, and
    type-level guards (`VerusCloneEq`, `VerusDistinctEq`, and the
    `ClosedSet`/`VerusClosedSet` lockstep contract emitted by
    `#[verin::closed_set]`) for semantic equivalence.

## Verified Proof Inventory

1. **Kernel, Constructors & Helpers (`verin-core`):** `Refined::from_proven`,
    `as_inner`, `into_inner`, `weaken`, `const_try_new` for `IndexBelow<N>`,
    `Within`, `AtLeast`, `AtMost` across all 11 integer widths,
    `get_from`, `set_in`, `checked_add`, and `checked_sub` on
    `Refined<usize, IndexBelow<N>>`, zero-TCB
    `bytes_eq` (`out == (lhs@ == rhs@)`), and verified `verus_try_new` /
    `verus_try_new_ref` / `verus_try_push_*` / `verus_first` / `verus_last` /
    `verus_as_str` / `verus_as_str_ref` / `verus_as_str_refined` /
    `verus_clone*` / `verus_len` / `verus_is_empty` kernel constructors for
    `String` / `&str` (`VerusStrPred` including `LenChars`), `Vec<T>`
    (`LenItems`, `Distinct`, `And<LenItems, Distinct>`), and `BTreeMap<K, V>`
    (`LenEntries`).
1. **Production `exec` Proofs (`verin-core`):**
    - `primitive::path::check_normal_relative_path_bytes`: complete
      bidirectional equivalence
      `out.is_ok() <==> spec_normal_relative_path(bytes@)` proving absence of
      empty paths, backslashes, control/DEL bytes, leading `/`, Windows drive
      prefixes, empty segments, `.` segments, and `..` parent-directory
      segments.
    - `algebra::schema`: `mask_range`, `CharSet` methods (`literal`, `union`,
      `intersect`, `is_empty`, `contains`, `ascii_chars`) proved
      `by(bit_vector)`, plus `min_opt`, `intersect_int_interval`, and
      `intersect_usize_bounds` proved sound and well-formedness-preserving on
      the verified `exec` bodies (paired with their plain-Rust cfg twins).
    - `boundary::date::ymd_to_ce_days`: overflow-freedom across all `i32`/`u32`
      inputs, exact bidirectional calendar validity, epoch anchors, strict
      monotonicity (`lemma_ce_days_monotone`), and full two-way inverse
      bijection (`lemma_ce_days_roundtrip` and `lemma_ce_days_to_ymd_roundtrip`
      with `spec_ce_days_to_ymd`), reused directly at proc-macro compile time
      by `verin-macros-impl` (with `i32` / `chrono::NaiveDate` range gates
      enforced separately).
    - `boundary::uuid::check_uuid_version_bytes`: verified RFC 9562 variant and
      version nibble classification across versions 1, 3, 4, 5, 6, 7, and 8.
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
      proof (`verus_try_from_pairs`), and O(1) panic-free `get`. Under Verus
      verification (`cfg(verus_keep_ghost)`), `TotalMap::from_fn` and
      `TotalMap::map` require `F: Fn(...)` (rather than plain Rust's
      `F: FnMut(...)`, including plain builds with `--features verus`) because
      `vstd` cannot preserve loop-invariant `f.requires`/`f.ensures` across
      mutated `FnMut` states.
1. **Algebraic & Widening Soundness (`verin-core/src/verus_proofs.rs`):**
    Soundness of all sealed numeric and index `Implies` widening edges (plus an
    arithmetic duration interval-inclusion lemma), and
    `SpecIntSchema` / `Schema::intersect` soundness, extensional commutativity,
    and idempotence (up to membership equivalence across closed-set order and
    empty-alphabet normalization; opaque markers indicate conservative
    over-approximation) verified directly against the real `CharSet`,
    `ValidationCollector`, `normalize`, and `intersect_int_interval`
    implementations. For checked conversions between `Duration` domains, call
    `Target::try_new(source.into_inner())` or `Refined::try_weaken` via
    `DomainType::into_refined` / `from_refined`.
1. **Downstream Consumers (`tests/{plain,no_std,verus}_consumer`):** Automatic
    `#[verifier::type_invariant]`, verified `Clone` (for non-`Copy` types
    and generated errors), and `View` (`@`) propagation in
    `tests/verus_consumer`, paired with strict `clippy::restriction`
    (`tests/plain_consumer`) and `#![no_std]` + `alloc`
    (`tests/no_std_consumer`), covering:
    - Numeric `#[verin::domain]` (`..=100`, `1024..=65535`, `1..`, `..=0`,
      `index_below(4)` with `get_from`/`set_in`, verified `const_new::<N>()`,
      single-target `widens_to(Port)` and multi-target
      `widens_to(Port, UserPort)`).
    - String / byte / char / path `#[verin::domain]` (`bytes(2..=4)`,
      `chars(2..=8)`, `each_char(...)`, ASCII character literals via
      `AsciiByte<B>`, `borrowed = FooRef`, `normalize(trim_ascii)`,
      `normalize(ascii_uppercase)`, `normalize(ascii_lowercase)`,
      `normal_relative_path` -> `FlightCode` / `FlightCodeRef`, `DisplayLabel`,
      `SafeRelPath`, `SlugCode`, `NormalizedCode`).
    - Collection `#[verin::domain]` (`Vec<T>`: `len(1..=4), distinct`,
      `len(1..=8)`, `distinct`; `BTreeMap<K, V>`: `len_entries(1..=4)` with
      verified `Clone` -> `SmallIds`, `NonEmptyTags`, `UniqueNums`, `SmallMap`).
    - `#[verin::closed_set]` (`CabinClass`, `InternalStatus`): `VerusClosedSet`,
      auto-generated index bijection, wire-byte injectivity, wire round-trip
      bijection proofs, and `TotalMap<CabinClass, u32>` panic-free lookup.
      Under Verus, callers access wire bytes unambiguously through the public
      `verin::verus_spec::VerusClosedSet` trait
      (`<T as verin::verus_spec::VerusClosedSet>::spec_wire_bytes(c)`), avoiding
      collisions with user callbacks or local traits named `spec_wire_bytes`;
      opting into `#[verin::closed_set(spec_wire_bytes)]` also emits the
      inherent forwarding method `c.spec_wire_bytes()` at the enum's visibility
      (`open`, `open(crate)`, `open(super)`, `open(in ...)`, or module-private
      `closed`).
    - `#[verin::model]` (Verus-eligible field constraints and/or
      `exec = ..., spec = ...` cross-field verified invariants with `try_new`,
      `try_new_all`, and `try_new_all_capped` on `EditSpan`, `BoundedSpan`,
      `BytePatch`, `VerifiedRecord`, and `BoundedWindow`, sealed by
      `ModelSeal` against unvalidated construction). Under Verus, verified
      models expose inherent `spec_<field>(&self)` accessors and
      `spec_invariant(&self)`. The macro recognizes `Self::`, `Owner::`,
      `self::Owner::`, and `crate::Owner::` as the declaring type; use
      `<Alias>::method` for a type alias. Because proc macros cannot resolve
      paths, a longer path like `crate::orders::Owner::spec_n` is not treated as
      the declaring type (write `Self::spec_n` or `Self::spec_invariant`
      instead), while `crate::Sample::spec_n` can hide a getter when a root
      module shares the model's name (alias the module with
      `use crate::Sample as rules;` and call `rules::spec_n`; see
      `callback_paths` in `tests/verus_consumer`). Models also emit
      `<Model>Error::spec_err_tag` / `spec_expected_err_tags` unless a variant
      or callback on `<Model>Error` uses those names.
    - On a `Vec<T>` domain with only a `len` bound, Verus-verified `try_push`
      requires `T: Clone`, whereas plain Rust does not. Verus forbids mutating
      in place while the invariant is open because `Vec::push` may unwind, so
      the verified method checks the length, clones the vector (which may
      allocate), and pushes onto the clone. Construction and reads require only
      `T: Value`, so place the `T: Clone` bound on functions that push rather
      than on the domain type itself.
    - Functions can rely on the type invariants of their arguments without extra
      `requires` clauses; other facts about arguments may still need `requires`.
      (`core::time::Duration` is an opaque `#[verifier::external_body]` type in
      `vstd` without an `as_nanos` specification, so `Duration`, IEEE-754
      floating-point, and RFC 9562 UUID domains are verified bit-precisely with
      Kani CBMC instead of adding forbidden `uninterp spec` axioms.)
    - **Supported syntactic `derive` paths for verified `Clone`:** Because
      proc-macros inspect syntax before name resolution, Verus-verified `Clone`
      rewriting recognizes only canonical `derive` attributes (`#[derive(...)]`,
      `#[core::derive(...)]`, `#[std::derive(...)]`,
      `#[core::prelude::{v1,rust_2015,rust_2018,rust_2021,rust_2024}::derive]`,
      and `std::prelude::...` / leading-`::` / raw-ident spellings) with
      canonical `Clone` paths (`Clone`, `core::clone::Clone`,
      `std::clone::Clone`, and `core`/`std` prelude edition paths). The
      expansion imports the attribute and the `Clone` path of each stripped
      derive again beside the standard macros. Rust refuses a name bound to two
      different macros, so verification stops if `derive` or `Clone` is another
      macro. Only absolute `::core::marker::Copy` / `::std::marker::Copy` (and
      absolute prelude `Copy`) paths suppress verified `Clone` rewriting so
      shadowed relative `Copy` aliases never break verified `Clone`.
      User-defined derive aliases (such as `fake::Clone`) are left untouched so
      plain Rust and Verus preserve identical trait sets. Generic collection
      verified `Clone` impls also require `T: Clone` for every generic type
      parameter `T`, matching Rust's built-in `#[derive(Clone)]` dispatch.
    - **Attributes before a verified `Clone`:** An attribute macro between the
      Verin attribute and `#[derive(Clone)]` could remove the derive in plain
      Rust, so verification stops there, even if the macro keeps the derive. Put
      such a macro above the Verin attribute or below the derive. For example,
      `#[serde_with::skip_serializing_none]` goes first:

      ```rust
      #[serde_with::skip_serializing_none]
      #[verin::model]
      #[derive(Clone)]
      pub struct Packet {
          code: u8,
      }
      ```

      (To an `Option` field without `#[serialize_always]`, this macro adds a
      `serde` attribute. Unless another derive on the model registers `serde`,
      that does not compile in plain Rust either.) Helper attributes such as
      `serde`, tool attributes such as `rustfmt::skip`, and the built-in
      attributes `allow`, `deny`, `deprecated`, `doc`, `expect`, `forbid`,
      `must_use`, `non_exhaustive`, `repr` and `warn` may stand there. So may
      other derives, if `derive` has one of the paths listed above.
      `#[self::derive(Debug)]` is refused, even if it is the standard macro;
      write `#[derive(Debug)]` or `#[::core::derive(Debug)]`. Verus itself
      refuses `extern crate self as core`.
    - **Conditional `Clone`:** The checks above run only under Verus, and Rust
      resolves each `cfg_attr` before it calls Verin. They cannot see that the
      other build gets different attributes, in either direction:
      `cfg_attr(verus_keep_ghost, derive(Clone))` gives `Clone` only to Verus,
      and `cfg_attr(not(verus_keep_ghost), strip_clone)` can take it from plain
      Rust alone. `cargo xtask verify` therefore rejects, on a Verin item, a
      `Clone` derive in any `cfg_attr`. Before a `Clone` derive, it also rejects
      any other attribute in a `cfg_attr`, except for Verin macros, `cfg`, the
      tool and built-in attributes above, and derives written `derive` or with a
      `core` or `std` path. Remove the condition, keep the paths of the derive,
      and put the other attributes below it. The checker reads only the source
      text of the folders that it audits in this repository. It trusts these
      names, so it misses an import or a module of the caller with such a name,
      and a Verin attribute or `Clone` derive with another name. It does not see
      whole items that a `cfg` switches, or items made by macros. A program that
      does not run the checker keeps the whole limit, so do not make `Clone`
      depend on `verus_keep_ghost` there.
    - **Verified `Clone` of distinct vectors and maps:** Verin proves that the
      clone preserves the invariant using `verin::verus_spec::VerusCloneEq`
      (cloning an element or key returns an equal value). Under Verus, distinct
      `Vec` domains, bounded `BTreeMap` domains, and models with a checked
      `BTreeMap` field therefore implement `Clone` only when the resolved
      element or key type implements `VerusCloneEq` (implemented for primitives,
      `bool`, `char`, `NonZero` integers, `String`, shared references, and
      `Option`/`Result`/`Box` thereof). If an alias such as
      `type u64 = (u8, u8)` hides a non-`VerusCloneEq` type, the domain still
      verifies while rejecting `clone()` under Verus; crates defining their own
      types can implement `VerusCloneEq`.

## Additional Assurance Layers

- **Kani Bounded Model Checking (`cargo xtask kani`):** 16 bit-precise CBMC
    proofs in `crates/verin-core/src/kani_proofs.rs` (run in CI: 10
    unconditional, 3 `uuid`, 2 `decimal`, 1 `chrono`) verify `Finite::check`,
    `FloatInRange::check`, `f32_inward_bounds`, `rational_to_f64_exact`,
    `Schema::intersect` on `FloatInterval`, `DurationInRange`,
    `DurationAtLeast`, `DurationAtMost`, `UuidVersion`, `parse_uuid_version`,
    `decimal_le`, and `ymd_to_ce_days` across all IEEE-754 `f32`/`f64` bits
    (quiet and signaling `NaN`, `-0.0`, `+0.0`, subnormals, `±∞`), all
    `(u64, u32)` `Duration` values, all 128-bit UUID patterns, `decimal_le`
    over 16-bit mantissas (`scale` in `0..=2`) and extreme 96-bit corner
    mantissas (`scale` in `{0, 1, 14, 28}`), and `ymd_to_ce_days` vs
    `NaiveDate::from_ymd_opt` over years `-400..=400` and extreme year
    boundaries with zero assumptions.
- **Proof-Mutation Testing (`cargo xtask verus-mutants`):** Configured via
    `.verus-mutants.toml`, auditing verified specs and `exec` implementations
    against automated Verus proof mutations and redundancy checks
    (`drop-requires`, `dead-refusal`): 100.0% kill rate (0 survivors) across
    `tests/verus_consumer` and the verified production `exec` proofs.
- **Per-Function Isolation (`cargo xtask rti`):** Verifies via
    `rust-test-isolator` that every public function achieves 100% 4-axis
    coverage independently under its own unit tests and its own property tests.
- **Coverage-Guided Fuzzing (`cargo xtask fuzz` & `cargo xtask skill-fuzz`):**
    LibFuzzer harnesses exercise streaming Serde deserialization
    (`fuzz_serde_streaming`), schema-intersection oracles
    (`fuzz_schema_oracle`), path/URL parsers (`fuzz_path_and_url`), proc-macro
    expansion panic-freedom across all five `verin-macros-impl` entrypoints
    (`fuzz_macros_no_panic`), and skill-prompt lowering (`fuzz-verin-to-rust`).
