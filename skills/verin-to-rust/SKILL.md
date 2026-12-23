---
name: verin-to-rust
description: >-
  Port verified verin domain types, closed sets, collections, models, and
  optional Verus proofs into tight, idiomatic, zero-verin standalone Rust
  code. Use when translating a verin prototype or library into a codebase that
  cannot depend on verin, while preserving state-space minimization, invariants,
  and boundary defenses without vestigial framework plumbing.
compatibility: Unified agent skills CLI
metadata:
  author: dkubb
  version: "2026-12-v1"
---

# Porting `verin` to Standalone Idiomatic Rust

Translate `verin` code into the tight, constrained Rust that a disciplined
engineer would have written by hand *prior* to `verin`.

Preserve every semantic obligation (unrepresentable invalid states,
zero-dead-variant errors, `#![forbid(unsafe_code)]`, boundary DoS caps where
needed) while deleting 100% of `verin`'s framework plumbing (`Refined<T, P>`,
`Predicate`, `Gate`, `DomainType`, `Value`, `StrRule`, `And`/`Or`/`Either`,
`verin::__private`, and unused `Schema` reflection).

## When to Activate

- Porting `verin`-modeled domain types, closed sets, models, or proofs into a
  repository that does not depend on `verin`.
- Lowering a verified `verin` prototype into standalone idiomatic Rust without
  leaving macro-expansion artifacts or dead wrapper APIs behind.

## When Not to Use

- The destination repository can depend on `verin` directly (use
  `skills/verin/SKILL.md` instead).
- You want a literal `cargo expand` dump rather than idiomatic hand-written
  Rust.

## Core Principles

1. **State-space minimization first, governed by usage:** Start with the
   tightest, most constrained representation that eliminates invalid states
   (`NonZero<T>`, semantic enums, fixed byte arrays, `BTreeSet`/`BTreeMap`,
   structural non-empty structs). When multiple representations are
   equivalently constrained, pick the one that best fits current callsites.
   **Usage overrides tightness:** do not pick a tighter representation if
   callsites would repeatedly convert it into another data structure only to
   use and throw it away (for example, keep a constrained `String` newtype
   rather than a binary enum if callsites primarily borrow `&str` under
   `#![forbid(unsafe_code)]`).
1. **Principle of least power:** Pick the simplest primitive that enforces the
   invariant and fits callsites. Never introduce generic complexity (e.g.,
   `impl Into<String>`, generic wrappers, custom `serde` visitors) without a
   concrete need.
1. **Ruthless callsite-driven pruning:** Inspect actual non-test callsites
   before writing methods or trait impls. Never emit "just in case"
   constructors, `const_new`, `as_inner`, `into_inner`, `Display`, `FromStr`,
   `AsRef`, `Borrow`, `FooRef`, `try_new_all`, `Arbitrary`, or `JsonSchema`.
1. **Adapt to the destination crate's dependencies and lints:** Read the target
   `Cargo.toml` first. Reuse crates already present (`thiserror`, a non-empty
   `Vec` crate, `serde`, `proptest`, `schemars`, `vstd`); never add new
   dependencies solely for porting. Honor the destination's lint profile
   (including `#![forbid(unsafe_code)]`, `missing_docs`, `clippy::restriction`).

## Construct-by-Construct Translation Rules

### 1. Bounded Integers, `index_below(N)`, and Widening

- **Carrier:** Use `core::num::NonZero<T>` (`NonZeroU16`, `NonZeroI32`, etc.)
  for *every* integer range that excludes `0` — including narrower ranges like
  `1024..=65535` and negative-only ranges like `-10..=-1`. Keep primitive `u8`,
  `i32`, etc. only when `0` is a valid state.
- **`index_below(N)`:**
    - If the `0..N` slots have distinct domain names, replace with a semantic
      `enum` (never synthetic `Index0`/`Index1` names).
    - Otherwise use the narrowest unsigned integer newtype that fits `0..N`
      (`u8` for `N <= 256`, `u16` for `N <= 65536`, else `usize`). If
      `get_from` has callsites under `clippy::indexing_slicing = "deny"`,
      localize one `#[expect(clippy::indexing_slicing, reason = "...")]`.
- **Errors:** Use a uniform enum even for single-cause rejections (for example
  `pub enum PortError { Zero }` or `AboveMax { value: u8 }`) with zero dead
  variants.
- **Constructors:** Shape around real non-test callsites. Prefer a total
  constructor only when the argument type already enforces every rule of the
  domain (`pub const fn new(raw: NonZeroU16) -> Self` fits `1..=65535`, whereas
  `1024..=65535` still requires `try_new` because `80` is a valid `NonZeroU16`).
  Otherwise emit `try_new` / `TryFrom` / `const_new<const N: T>()` only when
  non-test callsites need them.
- **Accessor:** `pub const fn get(self) -> T` (stdlib `NonZero::get` style).
  Emit `get_non_zero` or `From<Self> for T` only when needed (e.g., `From` for
  `#[serde(into = "...")]`).
- **Widening (`widens_to`):** Standard `impl From<Narrow> for Wide` inside the
  defining module with a compile-time `const { assert!(...) }` guard checking
  the bound containment — no `.widen()` inherent method.
- **Serde:** Plain `#[serde(try_from = "u16", into = "u16")]` (only when
  serialized). Always name the original `verin` carrier integer type on the
  wire even when the ported field is narrower (for example, use
  `#[serde(try_from = "usize", into = "usize")]` around a `u8` field ported
  from `index_below(4)`). Binary formats such as Bincode 1.3.3 free functions
  encode integer widths distinctly, so narrowing the wire type misaligns later
  fields on decode. For example, `bincode::serialize` writes a `usize` as eight
  bytes; reading it back as a `u16` consumes only two of them, and the next
  field starts on the remaining six.

```rust
use core::num::NonZeroU16;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(transparent)]
pub struct Port(NonZeroU16);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PortError {
    Zero,
}

impl Port {
    pub const MIN: NonZeroU16 = NonZeroU16::MIN;
    pub const MAX: NonZeroU16 = NonZeroU16::MAX;

    #[inline]
    pub const fn try_new(raw: u16) -> Result<Self, PortError> {
        match NonZeroU16::new(raw) {
            Some(nz) => Ok(Self(nz)),
            None => Err(PortError::Zero),
        }
    }

    #[inline]
    #[must_use]
    pub const fn get(self) -> u16 {
        self.0.get()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(transparent)]
pub struct UserPort(NonZeroU16);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UserPortError {
    BelowMin { value: u16 },
}

impl UserPort {
    pub const MIN: u16 = 1024;
    pub const MAX: u16 = u16::MAX;

    #[inline]
    pub const fn try_new(raw: u16) -> Result<Self, UserPortError> {
        match NonZeroU16::new(raw) {
            Some(nz) if nz.get() >= Self::MIN => Ok(Self(nz)),
            _ => Err(UserPortError::BelowMin { value: raw }),
        }
    }

    #[inline]
    #[must_use]
    pub const fn get(self) -> u16 {
        self.0.get()
    }
}

impl From<UserPort> for Port {
    #[inline]
    fn from(port: UserPort) -> Self {
        const { assert!(UserPort::MIN >= Port::MIN.get() && UserPort::MAX == Port::MAX.get()) };
        Self(port.0)
    }
}
```

### 2. Strings, Normalization, Borrowed Views, Discrete Formats, and Paths

- **Carrier:**
    - Start with the tightest structural representation when callsites don't
      need repeated `&str` borrowing — for example
      `enum GitTreeId { Sha1([u8; 20]), Sha256([u8; 32]) }` (zero invalid bit
      patterns, `Copy`, zero heap allocations) when callers store, compare,
      hash, or format at edges.
    - Avoid fixed ASCII byte arrays (`[u8; 40]`) when callsites need `&str`
      under `#![forbid(unsafe_code)]`, since borrowing `&str` safely requires
      re-validating UTF-8 on every call.
    - When callsites primarily borrow `&str` (avoiding repeated throwaway
      formatting), use `String` **only** as the private inner field of a
      constrained newtype whose constructor enforces length, alphabet, or path
      rules — never leave an unconstrained bare `String`.
- **Constructors:**
    - Normalizing domains (`normalize(trim, ascii_uppercase)`, etc.): take
      `raw: &str` directly so callers do not allocate a throwaway `String`
      before canonicalization.
    - Non-normalizing domains: match existing callsites (`&str` or `String`).
      Avoid `impl Into<String>` unless concrete callsites require it.
- **Accessors, traits, and borrowed views:**
    - Use `pub fn as_str(&self) -> &str` (drop `as_inner(&self) -> &String`
      unless a callsite needs `&String`).
    - Emit `AsRef<str>`, `Borrow<str>`, `Display`, `FromStr`, `into_inner`,
      `as_path`, and `FooRef<'a>` **only** when non-test callsites use them.
- **Serde on bounded strings:**
    - At **untrusted ingress boundaries** (HTTP/API payloads, external inputs):
      emit a custom `serde::de::Visitor` that rejects inputs exceeding `MAX`
      (plus normalization slack — `MAX + 64` for `trim`-normalized `verin`
      strings) *before* allocating a `String`.
    - For **trusted/internal data**: use plain
      `#[serde(try_from = "String", into = "String")]`. Note that for
      `trim`-normalized domains, `verin`'s `Deserialize` always enforces
      `MAX + 64` on the wire while plain `try_from = "String"` accepts
      arbitrarily padded strings.

### 3. Closed Sets (`#[verin::closed_set]`) and `TotalMap<K, V>`

- **Wire representation & `serde`:**
    - Beware that `#[derive(Deserialize)]` on a unit enum calls
      `deserialize_enum`, which accepts externally-tagged objects like
      `{"economy":null}` in `serde_json` (and integer variant indices in
      non-JSON formats), whereas `#[verin::closed_set]` only accepts capped
      wire strings.
    - When wire parity or ingress capping is required at an untrusted boundary,
      write a `serde::de::Visitor` whose `visit_str` is capped at the longest
      canonical variant byte length. Add a `visit_bytes` that passes valid
      UTF-8 to `visit_str`, because `verin` also reads text that a format
      passes as bytes. The same applies to string newtypes and field names.
    - Prefer `#[derive(Serialize, Deserialize)]` with
      `#[serde(rename_all = "...")]` / `#[serde(rename = "...")]` on trusted
      internal enums; prune `as_str`, `parse`, and `ALL` unless non-test
      callsites invoke them.
    - When `parse` is called directly, return `Option<Self>` if callers only
      branch on match/mismatch, or `Result<Self, FooError>` if callers report
      the bad wire value.
- **Replacing `TotalMap<K, V>`:** Choose the data structure to match variant
  count and callsite access patterns (specializing `V` to the concrete value
  type if only one value type exists):
    - Small sets / direct named access → named-field struct
      (`struct FareTable { economy: u32, business: u32, first: u32 }`) with
      exhaustive `match` lookup if indexed by enum value.
    - Larger sets or slice iteration → fixed array wrapper
      `struct Table<V>([V; N])` with exhaustive `match` indexing.

### 4. Bounded and Unique Collections

- **Check destination `Cargo.toml` first:** If the crate already depends on a
  non-empty `Vec` crate (e.g., `nonempty`, `vec1`), reuse it instead of
  hand-rolling a wrapper.
- **Non-empty (`len(1..=N)`):** Use `{ first: T, rest: Vec<T> }` (making
  non-emptiness structural with panic-free `first()` / `last()`) unless
  callsites need a contiguous `&[T]` slice, in which case keep a `Vec<T>`
  newtype.
- **Uniqueness (`distinct` / `distinct_by`):**
    - If insertion order does **not** matter and wire format permits: upgrade
      `Vec<T>` + `distinct` to `BTreeSet<T>`, and `Vec<Item>` +
      `distinct_by(Item::key)` to `BTreeMap<Key, RestOfItem>`. Note that
      switching `Vec<Item>` to `BTreeMap` changes JSON wire format from an
      array of objects to a JSON object unless a custom array `Serialize` /
      `Deserialize` impl is kept.
    - If insertion order **does** matter (or array JSON wire format must be
      preserved): keep `Vec` (or `{ first, rest }`) and check uniqueness on
      construction/`try_push`. Only reach for `IndexSet` / `IndexMap` when
      concrete scale + ordering requirements justify it (never "just in case").
- **Serde:** Beware that `#[serde(try_from = "BTreeSet<T>")]` and
  `#[serde(try_from = "BTreeMap<K, V>")]` silently deduplicate duplicate items
  or keys before `try_from` runs, whereas `verin` rejects duplicates.
    - **Sequences (`Vec<T>` with `len` / `distinct` / `distinct_by`):** At
      untrusted ingress boundaries, write a custom `SeqAccess` visitor that
      caps speculative `Vec::with_capacity` at `.min(MAX).min(64)`, decodes at
      most `MAX` elements (surfacing element type/domain errors immediately),
      probes element `MAX + 1` with a `DeserializeSeed` that returns the cap
      error without decoding, and then runs `try_new` (checking minimum length
      and uniqueness after the bounded prefix decodes). Do not probe with
      `serde::de::IgnoredAny`: it decodes the element, and formats such as
      bincode cannot skip a value.
    - **Maps (`BTreeMap<K, V>` with `len_entries`):** Write a custom
      `MapAccess` visitor that tracks `entries.len() < MAX`, probes entry
      `MAX + 1` with the same kind of seed, and rejects duplicate keys
      **immediately** upon decoding the key — before decoding the duplicate
      entry's value.

### 5. Multi-Field Models (`#[verin::model]`)

- Keep all fields private and validate **before** constructing `Self` in
  `try_new(...)`.
- Return `Copy` field getters **by value** (`pub const fn start(self) -> usize`)
  and non-`Copy` fields by shared reference (`&T`). Emit only getters and
  `into_parts` that have real callsites.
- **Prune `try_new_all` / `try_new_all_capped` / `ValidationReport`** unless a
  real callsite collects multiple errors at once; when one does, return a
  simple bounded `Vec<ModelError>` capped at the boundary limit.
- **Serde:** Beware that `#[derive(Deserialize)]` on a `RawModel` struct
  generates both `visit_map` (JSON objects) and `visit_seq` (positional JSON
  arrays such as `[4, 6]`). `#[verin::model]` always requests a struct when
  decoding, so map-only readers fail. In human-readable formats it writes maps
  and rejects positional arrays. In compact formats it writes structs and reads
  either a named map or a field-order sequence, whichever the decoder supplies.
    - When strict object-only JSON wire parity or streaming field caps are
      required at an untrusted boundary, write a `visit_map`-only
      `serde::de::Visitor` rejecting positional arrays, duplicate fields, and
      unknown fields.
    - Only use a private `#[derive(Deserialize)] #[serde(deny_unknown_fields)]`
      `RawModel` + `#[serde(try_from = "RawModel")]` when accepting positional
      sequences is acceptable on trusted/internal inputs.

### 6. Errors, Proofs, Tests, and OpenAPI Schemas

- **Error trait impls:**
    - If `thiserror` is already in the destination `Cargo.toml`, derive
      `#[derive(thiserror::Error)]`.
    - Otherwise write zero-dependency `core::fmt::Display` +
      `core::error::Error` by hand. Never add `thiserror` as a new dependency.
- **Verus (`verin::verus!`):**
    - Destination does **not** use Verus: strip all `spec fn`, `proof { ... }`,
      `requires`, `ensures`, and named returns to plain Rust, and ensure any
      critical proven edge properties are covered by unit or property tests.
    - Destination **does** use Verus: lower directly to native
      `vstd::prelude::verus!` with `#[verifier::type_invariant]` on the
      standalone struct/newtype.
- **Property & boundary tests:**
    - Always port direct boundary unit tests covering every error variant and
      boundary edge (`min`, `min - 1`, `max`, `max + 1`, invalid format/char).
    - If the destination repo uses `proptest` and property tests generate the
      type, write a direct 0%-rejection constructive `Arbitrary` (sampling
      directly from the valid range/alphabet). Otherwise omit `Arbitrary`.
- **`schemars`:** Emit `impl JsonSchema` only if the destination repo uses
  `schemars` and exports schemas for that type; otherwise prune completely.

## Porting Workflow

1. **Inventory target crate context:** Read the destination `Cargo.toml`
   (existing dependencies, MSRV, `[lints]`) and identify every real non-test
   callsite of each `verin` type being ported.
1. **Minimize representations:** Apply the carrier decision rules above
   (`NonZero<T>`, semantic enums, binary representations, `BTreeSet`/`BTreeMap`,
   existing non-empty `Vec` crate) before writing constructors.
1. **Implement minimal surfaces:** Emit only constructors, getters, errors, and
   traits backed by real callsites or boundary requirements, matching the
   destination's error and `serde` style.
1. **Port boundary defenses and tests:** Preserve DoS caps at untrusted ingress
   boundaries, port unit boundary tests (and constructive `Arbitrary` / native
   Verus proofs only where used in the destination repo). If you have the
   original `verin` implementation alongside the port and want high-assurance
   parity checking before dropping `verin`, see
   [differential-verification.md](./references/differential-verification.md).
1. **Verify under the destination's full gates:** Run `cargo test`, `cargo clippy`
   under the destination's lints, `cargo doc`, and `cargo verus verify` (if
   applicable), confirming zero `verin` dependencies remain.

## Validation Checklist

- Zero `verin`, `verin-core`, `verin-macros`, or vestigial `Refined`/`Gate`
  plumbing remains in the ported code.
- Every numeric range excluding `0` uses `NonZero<T>`, and every constrained
  domain rejects invalid values at construction with zero dead error variants.
- No "just in case" methods, traits, `const_new`, `try_new_all`, `Arbitrary`,
  or `JsonSchema` impls were emitted without real callsites.
- No new Cargo dependencies were added solely for porting; existing crates
  (`thiserror`, non-empty `Vec`, `serde`, `proptest`, `vstd`) were reused where
  present.
- Untrusted ingress boundaries preserve `MAX` / `MAX + 1` DoS caps.
- All destination tests, strict clippy lints, and docs pass cleanly.
