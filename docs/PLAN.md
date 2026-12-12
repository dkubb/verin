# `verin` Example-Driven Implementation Plan

Every milestone is a vertical slice that lights up one or more files in
[`examples/`](../examples/) under CI (`cargo xtask examples`) while keeping
`cargo xtask ci` and `100.00%` 4-axis coverage green at every step.

| Slice | Status | Focus | Examples Lit Up | Key Verification Gate |
| --- | --- | --- | --- | --- |
| **S0** | Done | Workspace skeleton (`verin`, `verin-core`, `verin-macros`, `verin-macros-impl`), `.mado.toml`, `xtask`, `justfile` | — | `cargo xtask ci` green on empty kernel |
| **S1** | Done | Layer 0 kernel (`Refined`, `pub(in crate::kernel) from_proven`, `Value`, `ModelSeal`, `Predicate`, `Normalize`, `Implies`, `DomainType`, `#[diagnostic::on_unimplemented]`) | — | `trybuild` rejects `Cell`/`RefCell`/`Mutex`; 100% cov |
| **S2** | Done | Numeric primitives, `IndexBelow`, atomic numeric errors, `Implies` widening, `#[verin::domain]` + `#[derive(verin::Value)]` (numeric + `const_new` + `widens_to`) | `01_discount_rate`, `11_rate_limit_widening` | `01` & `11` compile/run; `trybuild` rejects bad `const_new` & invalid `widens_to` |
| **S3** | Done | String `Normalize` (`trim`, `trim_ascii`, `ascii_uppercase`/`lowercase`), pure `Predicate<str>` (`chars`, `bytes`, `each_char`, `normal_relative_path`, `printable_line`), `borrowed = FooRef`, `predicate(Custom)` | `02_flight_code`, `06_upload_path`, `15_custom_iban_check` | `02`, `06`, `15` compile/run; zero `unsafe` on borrowed refs |
| **S4** | Done | `Duration` literal bounds (`250ms..=30s`, `..=5m`) + `#[verin::closed_set]` + `TotalMap` | `03_retry_backoff`, `08_cabin_class_fares` | `03` & `08` compile/run; duplicate wire strings fail compile |
| **S5** | Done | Collections (`len`, `distinct_by`, `len_entries`, `.first()`, `try_push`), `chrono` dates, `#[verin::model]` + `#[verin::check]` (`try_new` & bounded `try_new_all`) | `09_order_line_items`, `10_booking_window` | `09` & `10` compile/run; `try_new_all` bounded error cap |
| **S6** | Done | Quarantined foreign carriers (`float`, `decimal`, `url`, `uuid` RFC 9562 v1–v8, `regex`, `unicode`) in `boundary/` | `04_money_invoice`, `05_confidence_score`, `07_webhook_url`, `17_entity_uuid` | `04`, `05`, `07`, `17` compile/run; zero `from_proven` in `boundary/` |
| **S7** | Done | DoS-capped `serde` with required `const CAP_POLICY: CapPolicy` (no weak default) + strict `#[verin::model]` serde | `12_api_payload_dos_caps` | `12` compiles/runs; counting-deserializer matrix `<= MAX + 1` |
| **S8** | Done | Self-hosted `Schema` algebra + `schemars 1.2` `JsonSchema` + constructive `proptest` / `verin::testing` (`assert_boundaries`, `prop_total`) | `13_schema_and_openapi`, `14_proptest_boundaries` | `13` & `14` compile/run; 3-way `jsonschema` differential oracle |
| **S9** | Done | Verus proofs across Layers 0–2 + `verin::verus!` + Kani CBMC harnesses + `verus-mutants` + downstream `tests/verus_consumer` | `16_verus_ledger_proof` | `cargo-verus verify` 0 errors, 0 trigger notes; Kani 9/9; 0 `coverage(off)` |
| **S10** | Done | `verin::prelude`, `#[doc(alias)]`, `README.md`, `SKILL.md`, `llms.txt` / `llms-full.txt`, self-hosted `xtask`, three downstream consumers, fuzzing harnesses | All 17 examples | `plain_consumer`, `no_std_consumer` (zero `vstd`), `verus_consumer` green |
| **S11** | In Progress | Codex review hardening waves: macro hygiene, Verus consumer soundness, `Float32Interval` & recursive enum schemas, generator/shrink completeness, precision & performance refinements | All 17 examples | 100.00% 4-axis coverage, RTI 0 survivors, 67 pinned TCB sites, Verus 0 errors |
| **S12** | Planned | Upstream `symbiote` ergonomics: `struct`/`enum`/`const`/`ghost struct` + loop clause stripping in `verin::verus!`, composite `#[verin::model]`, generic collection domains + capped serde re-exports, opt-in serde/schemars workspace feature control, named `const` bounds & targeted `each_char(printable_line)` diagnostic | New consumer & Verus regressions | `plain_consumer`, `no_std_consumer`, `verus_consumer`, 100.00% 4-axis coverage, Verus 0 errors |
