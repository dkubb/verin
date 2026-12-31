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
| **S7** | Done | Size-limited `serde` with required `const CAP_POLICY: CapPolicy` (no weak default) + strict `#[verin::model]` serde | `12_api_payload_size_limits` | `12` compiles/runs; counting-deserializer matrix `<= MAX + 1` |
| **S8** | Done | Self-hosted `Schema` algebra + `schemars 1.2` `JsonSchema` + constructive `proptest` / `verin::testing` (`assert_boundaries`, `prop_total`) | `13_schema_and_openapi`, `14_proptest_boundaries` | `13` & `14` compile/run; 3-way `jsonschema` differential oracle |
| **S9** | Done | Verus proofs across Layers 0–2 + `verin::verus!` + Kani CBMC harnesses + `verus-mutants` + downstream `tests/verus_consumer` | `16_verus_ledger_proof` | `cargo-verus verify` 0 errors, 0 trigger notes; Kani 16/16; 0 `coverage(off)` |
| **S10** | Done | `verin::prelude`, `#[doc(alias)]`, `README.md`, `SKILL.md`, `llms.txt` / `llms-full.txt`, self-hosted `xtask`, three downstream consumers, fuzzing harnesses | All 17 examples | `plain_consumer`, `no_std_consumer` (zero `vstd`), `verus_consumer` green |
| **S11** | Done | Codex review hardening waves: macro hygiene, Verus consumer soundness, `Float32Interval` & recursive enum schemas, generator/shrink completeness, precision & performance refinements | All 17 examples | 100.00% 4-axis coverage, RTI 0 survivors, 67 pinned TCB sites, Verus 0 errors |
| **S12** | Done | Upstream `symbiote` ergonomics + `NonZero<T>` carriers + structural-first `SKILL.md`: `verin::verus!` items/loops, composite models, generic collections + capped serde exports, per-type serde/schemars controls, named `const` bounds, `NonZero{U,I}*` | New consumer & Verus regressions | `plain_consumer`, `no_std_consumer`, `verus_consumer`, 100.00% 4-axis coverage, Verus 0 errors |
| **S13** | Done | Verification system hardening: bounded feature-combination compile matrix + MSRV 1.85.0 check, `syn::parse_file` macro AST oracle, `schemars`-vs-`serde_json` differential oracle | Hardened CI & test oracles | `cargo xtask ci`, feature matrix green, MSRV 1.85.0 green, 100.00% 4-axis coverage |
| **S14** | Done | Codex review regression & soundness wave: `verin::verus!` raw/cfg/const/loop parser fixes, composite & collection hygiene/projection fixes, Wave 17H-3 shrink/schema refinements, history audit & push | Regression & soundness tests | 100.00% 4-axis coverage, RTI 0 survivors, 67 pinned TCB sites, Verus 0 errors |
| **S15** | Done | Urgent `symbiote` consumer blocker & `ab849fe` regressions: `verin::verus!` `impl` items (`type V`, `#![...]`, item macros), `FromStr` check-before-alloc, `schemars` per-generator/resource isolation, `testing` shrinking & `TestRunner` fixes | `symbiote-context`, schema & shrink regressions | 100.00% 4-axis coverage, RTI 0 survivors, Verus 0 errors |
| **S16** | Done | `verin::verus!` parser, proof erasure, and proof-consumer soundness (47 + 35 ledger items) | Verus dual-mode & erasure regressions | 100.00% 4-axis coverage, Verus 0 errors, RTI 0 survivors |
| **S17** | In Progress | Macro hygiene, `Self` scoping, and generic collection/domain soundness (38 ledger items) | Hygiene & generic collection regressions | 100.00% 4-axis coverage, RTI 0 survivors, MSRV 1.100.1 |
| **S18** | Planned | Serialization, wire injectivity, and schema/carrier boundary soundness (25 items) | Serde & schema boundary regressions | 100.00% 4-axis coverage, 3-way `jsonschema` oracle |
| **S19** | Planned | Constructive generators, shrinking monotonicity, and numeric bounds (36 items) | Generator & shrink regressions | 100.00% 4-axis coverage, zero-rejection proptest suite |
| **S20** | Planned | Documentation, skill, examples, and migration accuracy (26 ledger items) | Compiled doc/skill examples & `llms-full` | `cargo xtask lint`, `examples`, `llms-full --check` |
| **S21** | Planned | Tooling (`xtask`), standalone ports, and mutation-killing test hardening (78 items) | Hardened unit, property & `xtask` suites | 100.00% 4-axis coverage, RTI 0 survivors, mutant witnesses |

## Active Task Backlog

All open work is externalized here and worked strictly in order.

### S12 — Upstream Ergonomics & Structural Carriers

- [x] **S12-1:** `verin::verus!` `struct`/`enum`/`const`/`ghost struct` +
  loop clause stripping.
- [x] **S12-2:** Composite `#[verin::model]` without inline checks.
- [x] **S12-3:** Generic bounded collection domains (`Vec<T>`,
  `BTreeMap<K, V>`) and public capped serde re-exports.
- [x] **S12-4:** Workspace feature-unification controls (`no_serde`,
  `no_schemars`, `serde_cfg(...)`, `schemars_cfg(...)`) across `domain`,
  `closed_set`, and `model`.
- [x] **S12-5:** Named `const` range bounds (numeric, collection, string) and
  targeted `each_char(printable_line)` diagnostic.
- [x] **S12-6:** `NonZero<T>` and `NonZero{U,I}*` numeric carriers (preserving
  niche layout and zero-excluding signed schemas/proptests), structural-first
  guidance in `skills/verin/SKILL.md`, and docs/`llms-full.txt` refresh.

### S13 — Verification System Hardening

- [x] **S13-1:** Bounded feature-combination compile matrix in `xtask`
  (`--no-default-features`, `serde`, `schemars`, `proptest`, `verus`,
  `--all-features`) plus MSRV 1.85.0 syntax compatibility fixes (`let`-chains
  in `domain_str.rs` and `verin-core` `schemars`).
- [x] **S13-2:** Macro AST syntactic oracle (`syn::parse_file`) inside
  `verin-macros-impl` property tests so generated code is syntax-checked across
  all domain/model/verus shapes.
- [x] **S13-3:** `schemars`-vs-`serde_json` differential oracle covering
  generic collections, composite models, `NonZero*`, and `proptest`
  zero-rejection checks across all new carriers.

### S14 — Codex Review Soundness & Wave 17H-3 Refinements

- [x] **S14-1:** `verin::verus!` soundness fixes (raw `r#type` enum/composite
  module names, forwarding `cfg` attrs onto generated `pub enum` modules and
  re-exports, `const extern`/anonymous `const _`, `ghost!()`/`tracked!()` tuple
  type macros, loop clause expression/`0..invariant`/post-loop statement
  parsing).
- [x] **S14-2:** Composite and collection macro soundness fixes (derive
  composite reserved field names from constructor family, normalize
  `r#Clone`/`r#derive`, keep `distinct_by` projection type-checking and
  `WireInjective` at `max <= 1`, normalize raw/parenthesized `Vec`/`BTreeMap`
  spellings, attach field name context to model cap errors).
- [x] **S14-3:** Wave 17H-3 proptest and schema refinements (`DistinctVecTree`
  payload shrink recovery, discrete byte-length feasibility selection,
  singleton string `Just` tree, `max_len == 0` map shortcut, one-sided model
  date endpoints, map key sibling/chained `$ref` resolution).
- [x] **S14-4:** Audit unpushed commit history, run full verification gates,
  and push to `origin/main`.

### S15 — Urgent Consumer Blocker & ab849fe Regressions

- [x] **S15-1 (L32):** Three ordinary impl forms advertised under the broad impl
  heading fail plain expansion. (blocks symbiote-context impl View associated
  type)
- [x] **S15-2 (L209):** String validation and rendering repeat work. (includes
  domain_str FromStr check-before-allocate)
- [x] **S15-3 (L107):** Identical reference text in two resources can be
  mistaken for a cycle.
- [x] **S15-4 (L108):** Local key references in alternatives can resolve against
  the enclosing model.
- [x] **S15-5 (L109):** Projecting a referenced key can leave the map schema
  with an unresolved reference.
- [x] **S15-6 (L110):** Merging separate schema conditionals can reject a valid
  map key.
- [x] **S15-7 (L111):** A transparent wrapper around an uninhabited map key
  still admits names in the projected schema.
- [x] **S15-8 (L112):** String length limits can rule out integer and boolean
  map keys.
- [x] **S15-9 (L113):** Overlapping integer and number constraints can reject
  every valid map key.
- [x] **S15-10 (L128):** Independent schema generators on one thread can
  overwrite a sibling definition.
- [x] **S15-11 (L134):** Shrinking a string selector through modulo can move
  away from the first letter.
- [x] **S15-12 (L135):** Fixed string lengths can replace a failing minimum with
  a larger character.
- [x] **S15-13 (L136):** A fixed-length vector can lose a minimal failure while
  shrinking its length.
- [x] **S15-14 (L149):** One-cap distinct vectors rebuild their child strategy
  on every draw.
- [x] **S15-15 (L166):** Reusing a successful TestRunner silently skips seven
  later properties.

### S16 — verin::verus! Parser, Erasure & Proof Consumers

- [x] **S16-1 (L27):** The lower bound on successful into_report results repeats
  two public facts.
- [x] **S16-2 (L28):** Moving a public enum into the verified module changes a
  macro argument and the returned value.
- [x] **S16-3 (L29):** TotalMap::map requires a callback to accept values the
  map does not contain.
- [x] **S16-4 (L30):** An inert tool attribute can invent Clone or suppress a
  needed implementation in the verified build.
- [x] **S16-5 (L33):** Proof statements survive inside type-level constant
  expressions.
- [x] **S16-6 (L34):** Removing a proof statement can make necessary source
  braces fail a warning-free build.
- [x] **S16-7 (L35):** A union call in a specification constant is mistaken for
  another item.
- [x] **S16-8 (L36):** Parsing a specification constant as a Rust type rejects
  valid spec_fn types.
- [x] **S16-9 (L37):** Conditional cfg attributes can leave a disabled enum’s
  export active in verification.
- [x] **S16-10 (L38):** Changing only the first invariant operand can break an
  open-ended for loop.
- [x] **S16-11 (L39):** A macro named like a clause after the loop can be
  consumed with its body.
- [x] **S16-12 (L40):** A generic cast or a field name at the end of an
  invariant changes loop execution.
- [x] **S16-13 (L41):** Conditional and raw verifier attributes can survive into
  ordinary Rust.
- [x] **S16-14 (L42):** Forwarding a block to a loop with an invariant or to a
  function can prevent compilation.
- [x] **S16-15 (L43):** Erasing a nonempty proof block can leave a redundant
  semicolon.
- [x] **S16-16 (L49):** A generated public-enum module can collide with an
  existing type.
- [x] **S16-17 (L50):** Plain and verified APIs disagree on three const calls
  and two closure bounds.
- [x] **S16-18 (L55):** A free callback can rename a proof getter.
- [x] **S16-19 (L56):** Three former proof methods disappeared.
- [x] **S16-20 (L57):** Moving types into proof modules still changes path
  resolution.
- [x] **S16-21 (L58):** Proof imports make legal type names ambiguous.
- [x] **S16-22 (L85):** Forwarding an expression into Verus item fields or
  discriminants changes its value.
- [x] **S16-23 (L96):** Proof erasure can change a method receiver.
- [x] **S16-24 (L102):** Proof erasure can discard an ordinary returned value.
- [x] **S16-25 (L103):** A ghost header can still consume a following
  implementation.
- [x] **S16-26 (L206):** Verified getters repeat every field condition.
- [x] **S16-27 (S15-1 sibling):** Support remaining Rust impl forms in
  `verin::verus!` (`default fn`/`const`, pre-`=` `where` on assoc `type`,
  `unsafe`/`default impl`, qualified inherent `impl`, `unsafe fn`).
- [x] **S16-28 (S15-1 sibling):** Support remaining Verus impl/item forms in
  `verin::verus!` (bodyless `uninterp spec fn ...;`, `open(crate)`/`open(in)`,
  `const ... ensures`, `const exec fn`, `broadcast group`, leading `::verifier`
  in fn bodies).
- [x] **S16-29 (L27):** Empty proofs can survive in explicit unit positions.
- [x] **S16-30 (L29):** An adjacent block can replace a bounded loop body and
  execute repeatedly.
- [x] **S16-31 (L31):** A qualified callback can collide with the new shared
  invariant.
- [x] **S16-32 (L33):** Some string declarations cannot fall back to ordinary
  Rust during verification.
- [x] **S16-33 (L35):** Raw Verin helper names escape into the expanded
  declaration.
- [x] **S16-34 (L37):** An alias for a derive or Clone can prevent verification
  of an ordinary model.
- [x] **S16-35 (L39):** A comparison before a missing terminator can hide the
  next constant.
- [x] **S16-36 (L41):** Restricted closed sets cannot prove the wire shim equals
  the returned bytes.
- [x] **S16-37 (L43):** Qualified associated callbacks can collide with
  generated proof getters.
- [x] **S16-38 (L45):** A free callback inside a module named like its model can
  still rename a getter.
- [x] **S16-39 (L47):** A constant named open is mistaken for a function
  modifier.
- [x] **S16-40 (L49):** Calls named like Verus modifiers can end a specification
  prematurely.
- [x] **S16-41 (L51):** A specification type path starting with Self can fail in
  the wrapper.
- [x] **S16-42 (L53):** A no-else if can retain an empty proof when its closing
  brace is followed by a semicolon.
- [x] **S16-43 (L55):** A bare invariant operand named matches can replace the
  loop body with a following if body.
- [x] **S16-44 (L57):** A guarded Rust pattern named proof disappears after a
  compound scrutinee.
- [x] **S16-45 (L59):** Nonempty proof blocks in type-level constants can fail
  before erasure.
- [x] **S16-46 (L61):** A bounded iterator can lose its upper bound during proof
  erasure.
- [x] **S16-47 (L241):** Generic collection Clone bounds can change which method
  runs after verification.
- [x] **S16-48 (S16-E1):** A generated map proof helper can shadow a trait
  bound.
- [x] **S16-49 (S16-E1):** Proof helper constructors can hide constants used as
  domain bounds.
- [x] **S16-50 (S16-E1):** A generated proof helper can shadow the target of a
  widening conversion.
- [x] **S16-51 (S16-E1):** Explicitly local normalized borrowed strings can fail
  verification.
- [x] **S16-52 (S16-E1):** Explicitly local vector visibility can prevent
  verification.
- [x] **S16-53 (S16-E1):** A domain name can resolve to a generated proof
  helper.
- [x] **S16-54 (S16-E1):** A primitive-looking vector element alias can select
  an invalid equality proof.
- [x] **S16-55 (S16-E1):** A primitive-looking map key alias can invalidate
  generated model proofs.
- [x] **S16-56 (S16-E1):** An integer alias can select an incompatible numeric
  model proof.
- [x] **S16-57 (S16-E1):** Explicitly local model visibility can prevent
  verification.
- [x] **S16-58 (S16-E1):** A caller constant can capture a generated proof
  parameter.
- [x] **S16-59 (S16-E2):** A trailing unit expression can make a loop reject the
  following assignment.
- [x] **S16-60 (S16-E2):** A missing specification constant terminator can
  swallow an associated macro.
- [x] **S16-61 (S16-E2):** A parameter named union can end a requires clause
  early.
- [x] **S16-62 (S16-E2):** Empty proofs before a grouped or indexed array length
  can survive erasure.
- [x] **S16-63 (S16-E2):** An explicit generic argument list can break a
  specification type.
- [x] **S16-64 (S16-E2):** Grouping a condition containing a proof can leave a
  second proof in a no-else branch.
- [x] **S16-65 (S16-E2):** A unit tail can make an empty following loop execute.
- [x] **S16-66 (S16-E2):** A nested proof in a match scrutinee can erase the
  guarded pattern.
- [x] **S16-67 (S16-E2):** Empty proofs inside explicit unit-typed expressions
  (`let () = ...`, unit closure return) can survive erasure.
- [x] **S16-68 (S16-E3):** A Debug alias named Copy can suppress the verified
  Clone implementation.
- [x] **S16-69 (S16-E3):** A model field can hide a proof method on the
  generated error type.
- [x] **S16-70 (S16-E3):** A closed-set wire method can conflict with a callback
  or change trait lookup.
- [x] **S16-71 (S16-E3):** Importing Debug as Clone can make verification prove
  the opposite dispatch result.
- [x] **S16-72 (S16-E3):** An unrelated uppercase module can rename a proof
  getter or invariant.
- [x] **S16-73 (S16-E3):** A caller import can change the derives on generated
  error types.
- [x] **S16-74 (S16-E3):** A permitted derive imported as Default or Deserialize
  is rejected by its alias.
- [x] **S16-75 (S16-E4):** The NonZero alias fixtures leave collection calls
  unproved.
- [x] **S16-76 (S16-E4):** The fake Clone fixture does not detect an added Clone
  implementation.
- [x] **S16-77 (S16-E4):** The bundled reference omits the updated Clone
  guidance.
- [x] **S16-78 (S16-E4):** Model error tests miss the case where only the
  expected-tags name collides.
- [x] **S16-79 (S16-E4):** Closed-set tests can confuse the wire trait method
  with its inherent forwarding method.
- [x] **S16-80 (S16-E4):** The closed-set property can miss an incorrect first
  differing byte.
- [x] **S16-81 (S16-E4):** The standalone Verus consumer still fails its
  formatting check.
- [x] **S16-82 (S16-E4):** The milestone summary and published S16 backlog omit
  new S16-E1..S16-E4 tasks, and the E4 ledger line reference pointed to the
  wrong line.

### S17 — Macro Hygiene, Self Scoping & Generic Collections

- [x] **S17-1 (L13):** A generic distinct vector with a singleton cap still
  permits a lossy writer.
- [x] **S17-2 (L19):** Serde names can still capture types from macros.
- [x] **S17-3 (L23):** Nested and nominal model errors can still omit field
  identity.
- [x] **S17-4 (L46):** A collection parameter can shadow its generated error
  type.
- [x] **S17-5 (L47):** A wire marker can capture a type mentioned only in a
  where clause.
- [x] **S17-6 (L48):** Deserializer lifetimes shadow higher-ranked collection
  bounds.
- [x] **S17-7 (L51):** Local macro matchers change duplicate classification.
- [x] **S17-8 (L52):** Generated local functions can change a user predicate.
- [x] **S17-9 (L53):** Optional integrations can still hide const lengths.
- [x] **S17-10 (L54):** Generated lint overrides conflict with consumer policy.
- [x] **S17-11 (L66):** A generated const parameter can still capture a constant
  hidden in a macro.
- [x] **S17-12 (L67):** Borrowed string errors include NotNormalized when the
  alphabet already guarantees normalization.
- [x] **S17-13 (L68):** Deriving Value can require an unstored type to be a
  Value.
- [x] **S17-14 (L69):** A pruned error can still reserve a custom predicate’s
  name.
- [x] **S17-15 (L70):** Generated references make unused deprecated declarations
  fail under deny(deprecated).
- [x] **S17-16 (L71):** Aliasing a NonZero carrier prevents runtime
  construction, and an ordinary integer with that name also fails.
- [ ] **S17-17 (L73):** Model field constraints reject named bounds that domains
  accept.
- [ ] **S17-18 (L74):** Per-type emission gates reject literal boolean
  predicates.
- [ ] **S17-19 (L75):** Named zero and one caps restore unreachable duplicate
  errors and unnecessary ordering bounds.
- [ ] **S17-20 (L76):** Named positive vector minima lose first and last.
- [ ] **S17-21 (L77):** Conditional type parameters survive in generated type
  arguments.
- [ ] **S17-22 (L78):** Generic Self loses type arguments in collection payloads
  and key paths.
- [ ] **S17-23 (L80):** An alias named Vec or BTreeMap can change the inferred
  payload.
- [ ] **S17-24 (L81):** A transparent generic vector alias breaks distinct_by.
- [ ] **S17-25 (L82):** Moving Self into the distinctness checker changes which
  key is compared.
- [ ] **S17-26 (L84):** Equivalent vector and map type spellings change model
  eligibility.
- [ ] **S17-27 (L87):** A zero minimum duration exposes BelowMin.
- [ ] **S17-28 (L88):** Map length errors can be unreachable for finite key
  types.
- [ ] **S17-29 (L89):** A one-character string can retain a redundant
  byte-length error.
- [ ] **S17-30 (L94):** Pointer-sized boundary literals produce inconsistent
  public predicates.
- [ ] **S17-31 (L95):** The distinct-by shortcut stops checking projections.
- [ ] **S17-32 (L97):** Raw boolean identifiers collapse into literals in
  widening keys.
- [ ] **S17-33 (L98):** Forwarded expressions still lose grouping in three
  emitters.
- [ ] **S17-34 (L99):** Replacing Self crosses or misses scopes.
- [ ] **S17-35 (L100):** Equivalent string type spellings change verified model
  eligibility.
- [ ] **S17-36 (L101):** Optional features narrow string field support.
- [x] **S17-37 (L120):** The wire key proof omits the generic element Value
  bound.
- [x] **S17-38 (L121):** Trailing generic commas break the generated Serde impl.

### S18 — Serialization, Wire Injectivity & Schema Boundaries

- [ ] **S18-1 (L9):** Distinct URL values can merge during decoding, even inside
  a checked collection.
- [ ] **S18-2 (L10):** Buffered UUID readers can change the enum variant even
  with named MessagePack.
- [ ] **S18-3 (L11):** Nested sets can emit JSON that their projected schema
  rejects.
- [ ] **S18-4 (L12):** Decimal negative zero loses its sign across JSON despite
  typed equality.
- [ ] **S18-5 (L14):** Distinct map keys can write the same JSON name.
- [ ] **S18-6 (L15):** Model checks can depend on distinctions their codec
  erases.
- [ ] **S18-7 (L16):** Projected-key documentation omits the decode obligation.
- [ ] **S18-8 (L17):** Compact models can lose shape inside untagged enums.
- [ ] **S18-9 (L18):** Equivalent predicates admit different amounts of
  intermediate data.
- [ ] **S18-10 (L20):** Unrestricted floats can lose a value in JSON.
- [ ] **S18-11 (L21):** Decimal binary decoding depends on the downstream
  feature graph.
- [ ] **S18-12 (L22):** A model cannot read its own map in a map-only format.
- [ ] **S18-13 (L115):** Projecting a wide nonzero integer to a JSON map key can
  lose the zero exclusion.
- [ ] **S18-14 (L118):** Inlining a directly embedded recursive schema can make
  a child refer to its parent.
- [ ] **S18-15 (L119):** Named character bounds widen discrete ASCII byte
  lengths in JSON Schema.
- [ ] **S18-16 (L122):** Unannotated map fields lose key length constraints.
- [ ] **S18-17 (L123):** A JSON Value relay can move a finite f32 endpoint
  outside its schema.
- [ ] **S18-18 (L124):** A renamed Serde derive gives a closed set two
  spellings.
- [ ] **S18-19 (L125):** The schema test bridge merges distinct u128 values.
- [ ] **S18-20 (L126):** CharSet::literal overstates precision for non-ASCII
  characters.
- [ ] **S18-21 (L127):** The float membership oracle and mixed intersection
  disagree on nonrepresentable values.
- [ ] **S18-22 (L130):** Downstream format annotations reject valid raw
  collection values.
- [ ] **S18-23:** Classify non-string-keyable `type` arrays (`["array","null"]`,
  `["object","null"]`) and post-intersection `"object"`/`"array"`/`"null"` as
  `propertyNames: false`.
- [ ] **S18-24:** Support polyglot `$defs`+`definitions`, non-`$defs` internal
  pointers, `$anchor`, `$dynamicRef`, and Draft-07 `#anchor` `$id` in
  `schemars` map-key resolution.
- [ ] **S18-25:** Project `exclusiveMinimum`/`exclusiveMaximum`/`multipleOf`/
  `enum`/`const`/multi-`not` on integer/boolean map keys, `contentMediaType`+
  `contentSchema` pairing, and Draft-07 dead `$ref` siblings.
- [ ] **S18-26:** Moving a referenced condition away from its branch widens
  projected map keys.
- [ ] **S18-27:** Recursive map keys with a string variant lose the name
  constraint in projection.
- [ ] **S18-28:** Generated string validation repeats implied checks and can
  allocate before a conclusive length rejection.

### S19 — Constructive Generators, Shrinking & Numeric Bounds

- [ ] **S19-1 (L137):** NonZero shrinking can replace an already minimal
  counterexample with a larger one.
- [ ] **S19-2 (L138):** The signed NonZero strategy gives a legal interval
  midpoint no special weight.
- [ ] **S19-3 (L140):** One unreachable byte length can prevent a valid string
  strategy from starting.
- [ ] **S19-4 (L141):** Exact nonzero schemas on ordinary integer carriers still
  draw zero.
- [ ] **S19-5 (L142):** A zero endpoint blocks a valid widening between signed
  NonZero domains.
- [ ] **S19-6 (L143):** Named positive string lengths retain an unreachable
  Empty variant.
- [ ] **S19-7 (L144):** Named positive string lengths bypass the empty alphabet
  diagnostic.
- [ ] **S19-8 (L145):** Named carrier endpoints restore unreachable numeric
  error variants.
- [ ] **S19-9 (L147):** A wide explicit alphabet can exceed the string selector.
- [ ] **S19-10 (L148):** An impossible child makes legal empty collections fail
  generation intermittently.
- [ ] **S19-11 (L150):** Map keys never shrink even when there is no possible
  collision.
- [ ] **S19-12 (L151):** Individually valid NFC letters can still exhaust the
  entire budget in combination.
- [ ] **S19-13 (L152):** The nominal trimmed sampler loses the NFC requirement
  of a custom predicate.
- [ ] **S19-14 (L153):** Finite key sets lose necessary lengths.
- [ ] **S19-15 (L154):** A legal first element can prevent every continuation.
- [ ] **S19-16 (L155):** Model field samplers exclude accepted strings and
  lengths.
- [ ] **S19-17 (L156):** Numeric shrinking moves away from the target.
- [ ] **S19-18 (L157):** Recursive model strategies need a size budget.
- [ ] **S19-19 (L158):** Full support can still make a ten-key collection
  impractical.
- [ ] **S19-20 (L159):** The URL generator covers a small template family.
- [ ] **S19-21 (L160):** TotalMap generation repeats index work.
- [ ] **S19-22 (L161):** Closed-set schema draws can repeat labels.
- [ ] **S19-23 (L162):** The opaque integer property repeats a costly rejection
  stream.
- [ ] **S19-24 (L180):** Nonzero boundary checks skip a representable midpoint.
- [ ] **S19-25 (L203):** The flight code example silently runs zero string
  boundary checks.
- [ ] **S19-26 (L210):** Fixed-width hex generation rebuilds a general planner.
- [ ] **S19-27 (L212):** The public string boundary helper omits the midpoint.
- [ ] **S19-28 (L219):** Boundary checks can miss both string dimensions.
- [ ] **S19-29:** Add `lo == hi` singleton fast paths and deduplicate narrow
  `prop_oneof!` branches in `duration_domain_strategy`,
  `decimal_range_raw_strategy` (plus `inhabited.len() == 1` & zero-gated
  `neg_zero`), `date_range_strategy`, and 2-element ranges (`hi == lo + 1`).
- [ ] **S19-30:** Fix `DistinctVecTree::simplify()` so a duplicate collision
  complicates back to the first valid smaller candidate instead of exhausting
  `complicate()` and aborting element shrinking (plus clear `last` on
  `DistinctMapTree::complicate()` exhaustion).
- [ ] **S19-31:** Eliminate clamped no-op shrink steps in `DpStringTree` after
  cross-width shifts and drop redundant `groups.len() == 1` `prop_flat_map`
  and per-draw `Utf8Pools`/`build_utf8_dp` clones in `dp_str_strategy`.
- [ ] **S19-32:** Add a shared singleton & fixed-length shrink-monotonicity
  test matrix across all public strategies in `testing.rs`.
- [ ] **S19-33 (L273):** A distinct vector shrinker never retries a key freed by
  a later edit.
- [ ] **S19-34 (L274):** Collision rollback can skip a smaller valid
  counterexample.
- [ ] **S19-35 (L275):** Weighted selection can lose a failing minimum even when
  shrinking finishes.
- [ ] **S19-36 (L276):** The string planner omits legal lengths just before a
  distant maximum.

### S20 — Documentation, Skill, Examples & Migration Accuracy

- [ ] **S20-1 (L31):** The README assigns the zero-vstd check to the wrong
  consumers.
- [ ] **S20-2 (L44):** Verified try_push adds a Clone requirement for generic
  values.
- [ ] **S20-3 (L45):** The proof example and guide overstate automatic type
  invariants.
- [ ] **S20-4 (L62):** The trait docs describe downstream obligations as
  compiler guarantees.
- [ ] **S20-5 (L63):** Either can have an unreachable arm even when both
  operands fail independently.
- [ ] **S20-6 (L64):** The NonEmptyVec documentation names a nonexistent
  associated constant.
- [ ] **S20-7 (L65):** The NonZeroPercent example needs a feature-compatible
  declaration.
- [ ] **S20-8 (L72):** The closed-set expander still claims every attribute
  argument fails.
- [ ] **S20-9 (L79):** The byte cap documentation promises an earlier parser
  stop.
- [ ] **S20-10 (L83):** The examples index lists a conflicting Value derive for
  LineItem.
- [ ] **S20-11 (L86):** The Value documentation promises every standard
  collection.
- [ ] **S20-12 (L90):** The Chain migration needs an example for nested built-in
  normalizers.
- [ ] **S20-13 (L91):** The README shorthand for UUID versions includes an
  unsupported version.
- [ ] **S20-14 (L92):** The zero-dead-error claim omits full-carrier ranges.
- [ ] **S20-15 (L93):** RepoRelPath documentation excludes valid colons.
- [ ] **S20-16 (L114):** The design guide promises exact rejection for opaque
  trimming rules.
- [ ] **S20-17 (L116):** A quoted fixed-point Decimal with one fractional digit
  can round into range.
- [ ] **S20-18 (L117):** The Decimal guide says all unquoted JSON numbers pass
  through f64.
- [ ] **S20-19 (L129):** Exhaustive Schema matches require migration.
- [ ] **S20-20 (L139):** The carrier guide groups index predicates with ranges
  that accept different types.
- [ ] **S20-21 (L146):** The guide overpromises automatic Arbitrary.
- [ ] **S20-22 (L181):** The example introductions overstate what runs.
- [ ] **S20-23 (L205):** Installing rust-src changes expected diagnostics in the
  UI suite.
- [ ] **S20-24 (L280):** The design guide overstates the reporting limit at
  zero.
- [ ] **S20-25 (L281):** The duration conversion guide omits the method
  receiver.
- [ ] **S20-26 (L282):** The design guide names three unavailable string APIs.

### S21 — Tooling, Standalone Ports & Mutation-Killing Tests

- [ ] **S21-1 (L167):** The standalone EditSpan property rarely pairs large,
  related endpoints.
- [ ] **S21-2 (L168):** The shell lint detector misses four runnable Bash
  shebang forms.
- [ ] **S21-3 (L169):** The public API naming check disagrees on equivalent Rust
  exports.
- [ ] **S21-4 (L170):** The task runner reports success after a failed write to
  a child process.
- [ ] **S21-5 (L171):** Task scratch guards can claim a pre-existing result and
  delete another run’s files.
- [ ] **S21-6 (L172):** The standalone GitTreeId low-nibble diagnostic depends
  on a lucky random draw.
- [ ] **S21-7 (L173):** The standalone OrderLines comparison omits is_empty.
- [ ] **S21-8 (L174):** The standalone CarrierCode generator can miss both sides
  of its decode limit.
- [ ] **S21-9 (L175):** Standalone EditSpan tests miss the exact UTF-8 key
  cutoff.
- [ ] **S21-10 (L176):** The standalone EditSpan differential tests miss changes
  to JSON field order and error precedence.
- [ ] **S21-11 (L177):** The macro syntax property accepts malformed code inside
  emitted tokens.
- [ ] **S21-12 (L178):** The self-referential model tests miss a Clone-only
  change.
- [ ] **S21-13 (L179):** The NonEmptyVec example still fails after removing the
  seal.
- [ ] **S21-14 (L182):** Model tests miss a lost error cap between validation
  phases.
- [ ] **S21-15 (L183):** Composite tests miss a skipped first field type check.
- [ ] **S21-16 (L184):** Three callback assertions in the hygiene fixture always
  pass on legal fields.
- [ ] **S21-17 (L185):** Negative minimum subnormals can disappear from both
  samplers without a test failure.
- [ ] **S21-18 (L186):** The direct weaken method lacks a negative compilation
  test.
- [ ] **S21-19 (L187):** Signed widening tests miss a minimum of zero
  substituted for the carrier minimum.
- [ ] **S21-20 (L188):** The docs task can change a tracked Markdown filename.
- [ ] **S21-21 (L189):** Path tests miss the order of overlapping errors.
- [ ] **S21-22 (L190):** Standalone path tests miss both owned conversion
  directions.
- [ ] **S21-23 (L191):** The signed-key regex tests miss canonical zero.
- [ ] **S21-24 (L192):** Mixed float tests miss lower-endpoint rounding.
- [ ] **S21-25 (L193):** Consumer tests miss changes to the Cargo tree format.
- [ ] **S21-26 (L194):** The path and hex tests miss character-set changes.
- [ ] **S21-27 (L195):** Binary UUID writing can regress unnoticed.
- [ ] **S21-28 (L196):** Conjunction and rational error priority can change
  undetected.
- [ ] **S21-29 (L197):** Two regex test fixtures compile and leak the same
  expression on every check.
- [ ] **S21-30 (L198):** Model decoding tests miss loss of constrained field
  handling.
- [ ] **S21-31 (L199):** The compact EditSpan reader can change an endpoint
  undetected.
- [ ] **S21-32 (L200):** Index widening tests miss equality at the exclusive
  upper bound.
- [ ] **S21-33 (L201):** Total map and URL error-order tests miss overlapping
  failures.
- [ ] **S21-34 (L202):** Example bundling can read the wrong Unix file.
- [ ] **S21-35 (L204):** Two precision changes still survive the ordinary core
  tests.
- [ ] **S21-36 (L207):** Fixed checks repeat in property loops.
- [ ] **S21-37 (L208):** Schema tests repeatedly compile the same validators.
- [ ] **S21-38 (L211):** The negative-only regex branch lacks a discriminating
  upper bound.
- [ ] **S21-39 (L213):** The new standalone reader lacks a discriminating
  owned-string test.
- [ ] **S21-40 (L214):** Tree ID ordering tests miss same-width differences.
- [ ] **S21-41 (L215):** Lower f32 limits can drift independently in the
  constructor and schema without failing tests.
- [ ] **S21-42 (L216):** The public f32 clamp and older schema route lack
  independent rounding checks.
- [ ] **S21-43 (L217):** Empty f32 declarations lack tests for both rounding
  directions.
- [ ] **S21-44 (L218):** Float projection tests can miss one representation.
- [ ] **S21-45 (L220):** A count of 64 callbacks does not establish 64 draws.
- [ ] **S21-46 (L221):** Equality and hashing tests miss interior differences.
- [ ] **S21-47 (L222):** Two widening paths miss an unsigned high bit.
- [ ] **S21-48 (L223):** Skipping a first enum payload goes unnoticed.
- [ ] **S21-49 (L224):** Model codec tests overlook framing and UTF-8 key
  lengths.
- [ ] **S21-50 (L225):** Date parser tests miss signed leap years and adjacent
  extrema.
- [ ] **S21-51 (L226):** The exhaustive Unicode test copies the input buffer.
- [ ] **S21-52 (L227):** Closed-set proof expansion compares every pair.
- [ ] **S21-53 (L228):** The compact differential test loses field content.
- [ ] **S21-54 (L229):** A forwarded flag contradicts the RTI property.
- [ ] **S21-55 (L230):** Numeric conversion tests miss narrowing errors.
- [ ] **S21-56 (L231):** Core tests miss single-coordinate changes.
- [ ] **S21-57 (L232):** The duration parser tests miss multiplication overflow.
- [ ] **S21-58 (L233):** The generated target tests count commands but ignore
  their arguments.
- [ ] **S21-59 (L234):** The seven-character path test accepts incomplete
  support.
- [ ] **S21-60:** Add a single-shot `TestRunner` helper or `xtask verify` guard
  preventing reused `TestRunner::run` calls from silently skipping properties.
- [ ] **S21-61 (L245):** A cfg flag named coverage triggers a false coverage
  diagnostic.
- [ ] **S21-62 (L247):** The verifier counts inert tool metadata as Verus
  directives.
- [ ] **S21-63 (L249):** The verifier reports inert metadata as a coverage
  attribute.
- [ ] **S21-64 (L251):** A tool path can make the verifier treat a plain struct
  as a Verin model.
- [x] **S21-65 (L253):** Four proof emitter hunks fail the formatting check.
- [x] **S21-66 (L255):** The formatting gate rejects a tool attribute inside a
  quoted enum.
- [ ] **S21-67 (L257):** The repository verifier treats inert tool attributes as
  forbidden derives.
- [ ] **S21-68 (L259):** Rejecting a legal scale silently skips decimal proof
  comparisons.
- [ ] **S21-69 (L260):** The fake command runner discards output fixture write
  failures.
- [ ] **S21-70 (L261):** The verifier can miss doc(hidden) after an alias.
- [ ] **S21-71 (L262):** The help command reports success after its writer
  fails.
- [ ] **S21-72 (L263):** The standalone JSON comparison can pass after no JSON
  was written.
- [ ] **S21-73 (L264):** Length and uniqueness checks can miss reordered values
  and replaced payloads.
- [ ] **S21-74 (L265):** The distinct-prefix property never tests unsorted
  inputs.
- [ ] **S21-75 (L266):** The distinct vector tail regression passes without
  shrinking a pair.
- [ ] **S21-76 (L267):** Reversing the discrete byte-length shrink order escapes
  the current tests.
- [ ] **S21-77 (L268):** The new one-sided date tests miss a one-day loss at
  either carrier endpoint.
- [ ] **S21-78 (L269):** The new map key regression never constructs the
  intended sibling reference.
