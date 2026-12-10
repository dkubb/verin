# `verin` Examples (Design-by-Example)

Each file in this directory demonstrates **one focused aspect** of `verin` using
concrete Domain-Driven Design (DDD) value objects, entities, and boundaries.
Every example is self-contained and follows the same four-part flow:

1. **Invariant & least-power choice** — why this constraint is the weakest
   sufficient shape for the domain.
1. **Domain declaration** — nominal types with private inner storage and
   automatically generated, zero-dead-variant error enums.
1. **Pure domain logic** — functions that consume refined types directly with
   no defensive `assert!` or re-validation.
1. **Boundary assertions** — valid construction, ergonomic access/conversions,
   and exact structured error matching on invalid inputs.

## Problem-to-Example Index

| Problem / Domain Concept | Example | Key `verin` Feature |
| --- | --- | --- |
| Bounded integer (`0..=100`) & total math | [01_discount_rate.rs](01_discount_rate.rs) | `#[verin::domain(..=100)]`, `const_new` |
| Normalized string code + zero-alloc borrow | [02_flight_code.rs](02_flight_code.rs) | `trim`, `chars`, `each_char`, `FromStr`, `Borrow<str>`, borrowed ref |
| Human-readable duration bounds | [03_retry_backoff.rs](03_retry_backoff.rs) | `250ms..=30s`, compile-time `const_from_secs` |
| Fixed-point currency & tax rates | [04_money_invoice.rs](04_money_invoice.rs) | `Decimal` range, `max_scale` |
| Probability / ML score without `NaN` | [05_confidence_score.rs](05_confidence_score.rs) | Finite float range `0.0..=1.0`, rejects `NaN` / `±inf` |
| Safe relative file upload path | [06_upload_path.rs](06_upload_path.rs) | `normal_relative_path` blocking `..`, roots, NUL |
| SSRF-hardened webhook URL | [07_webhook_url.rs](07_webhook_url.rs) | `http_url` (`<= 2048` bytes, no userinfo/fragment) |
| Finite wire enum + exhaustive pricing table | [08_cabin_class_fares.rs](08_cabin_class_fares.rs) | `#[verin::closed_set]` + `TotalMap<K, V>` |
| Non-empty unique order line items | [09_order_line_items.rs](09_order_line_items.rs) | `len(1..=64)`, `distinct_by`, `.first()`, `try_push`, `#[derive(verin::Value)]` |
| Cross-field date window + form errors | [10_booking_window.rs](10_booking_window.rs) | `#[verin::model]`, `#[verin::check]`, `try_new` vs `try_new_all` |
| Proof-preserving widening & array indexing | [11_rate_limit_widening.rs](11_rate_limit_widening.rs) | `widens_to(...)`, `index_below(N)`, `get_from` |
| DoS-capped HTTP JSON ingress | [12_api_payload_dos_caps.rs](12_api_payload_dos_caps.rs) | Pre-alloc / streaming `serde` caps, strict fields |
| Verified `Schema` algebra & OpenAPI export | [13_schema_and_openapi.rs](13_schema_and_openapi.rs) | `Schema` intersection/empty check + `schemars` `JsonSchema` |
| Constructive property & boundary testing | [14_proptest_boundaries.rs](14_proptest_boundaries.rs) | `Arbitrary` (works with `trim`), `assert_boundaries`, `prop_total` |
| Custom domain checksum invariant | [15_custom_iban_check.rs](15_custom_iban_check.rs) | Custom pure `Predicate<str>` via `predicate(IbanChecksum)` |
| Downstream Verus formal proofs | [16_verus_ledger_proof.rs](16_verus_ledger_proof.rs) | Carried `#[verifier::type_invariant]` with zero code changes |
| Nominal RFC 9562 versioned entity UUIDs | [17_entity_uuid.rs](17_entity_uuid.rs) | `uuid_v7`, `uuid_v4` (variant + version checks, excludes nil/max) |
