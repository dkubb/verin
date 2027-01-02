---
name: verin
description: >
  Model Rust domain types, multi-field models, size-limited serde boundaries,
  OpenAPI schemas, constructive proptests, and optional Verus formal proofs
  using the verin crate.
---

# Using `verin` Correctly

Follow this playbook whenever defining validated domain types, API payloads, or
verified functions with `verin`.

## 0. Prefer Structural Rust Types First, Invariants Second

Before writing a `verin` predicate or Verus proof, exhaust what Rust's own
structural type system makes unrepresentable at zero runtime and proof cost:

- **Enums / ADTs over booleans & status flags:** Replace correlated `bool` or
    `Option` fields with an `enum` whose variants carry only the data valid in
    each state.
- **`Option<T>` over sentinel values:** Never encode absence as `0`, `-1`, or
    `""`.
- **Fixed-size arrays `[T; N]` over length-checked `Vec<T>`:** Use `[T; N]`
    when the count is statically fixed.
- **`core::num::NonZero*` / `NonZero<T>` over unconstrained `>= 1` or `!= 0`
    checks:** Use `NonZeroU8`..`NonZeroUsize` or `NonZeroI8`..`NonZeroIsize`
    (preserving the `Option<Self>` niche!) instead of wrapping `u8` with `1..`
    or `i32` with a manual non-zero guard. Combine `NonZero*` with
    `#[verin::domain(...)]` when an upper or tighter range bound is also needed
    (e.g., `#[verin::domain(1..=100)] #[derive(Debug)] pub struct
    NonZeroPercent(NonZeroU8);` auto-canonicalizes to `AtMost<100>`, preserves
    `size_of::<Option<Self>>() == 1`, and exposes `const_new::<50>()`).
- **Then layer `verin` and Verus** for value-level invariants Rust's structural
    type system cannot express (numeric ranges, normalized strings, bounded or
    distinct collections, cross-field model invariants, and formal proofs).

## 1. Choose the Least-Power Primitive

1. **Integer ranges, `NonZero<T>`, & array indices:** Use
    `#[verin::domain(min..=max)]`, `#[verin::domain(min..)]`, or
    `#[verin::domain(..=max)]` on built-in integers (`i8..=i128`, `isize`,
    `u8..=u64`, `usize`) or their `core::num::NonZero<T>` forms. Use
    `#[verin::domain(index_below(N))]` only on `usize`.
    - Named `const` path bounds are supported across numeric, `index_below`,
        collection (`len`, `len_entries`), and string (`chars`, `bytes`)
        domains (e.g., `1..=MAX_PLACES`, `len(0..=MAX_ITEMS)`), except the
        two-length form `bytes(40 | 64)`, which requires integer literals. When
        the type is verified by Verus, declare referenced `const` bounds inside
        `verin::verus! { pub const MAX: u16 = 256; }` so Z3 can inspect them.
    - For integer domains, including indices, `const_param(u8)` sets the
        input type of `const_new`. For example, use
        `#[verin::domain(1..=100, const_param(u8))]` on `struct Percent(Byte);`
        to pass a typed `Byte` constant when `type Byte = u8;`. Unrecognized
        carriers default to `i128`. Any integer primitive except `u128` is
        supported, and carrier and range checks still apply.
    - On fixed-width integers and their `NonZero*` forms, ranges with exactly
        one literal carrier limit (such as `0..=MAX` on `u8` or
        `1..=MAX` on `NonZeroU8`) auto-canonicalize to `AtMost<MAX>` /
        `AtLeast<MIN>` (dropping the unreachable error arm). On `NonZero*`
        domains, `const_new<const N: prim>()` defaults to the underlying
        primitive integer for recognized spellings and rejects `0` and
        out-of-range constants at compile time; signed `NonZeroI*` ranges
        spanning `0` emit `not: { const: 0 }` in JSON Schema and sample
        zero-free in `proptest`. A named limit keeps its error even at the
        carrier extreme; use `..=100` instead of `FLOOR..=100` for `FLOOR = 0`
        on `u8`. Full ranges with two literal or two named endpoints and
        ranges on aliased/opaque carriers keep both endpoints. For
        pointer-sized domains and model fields, the macro recognizes only the
        unsigned floor (`0` for `usize`, `1` for `NonZeroUsize`), and only
        beside a literal; use one-sided syntax to omit a target-dependent
        limit or the floor beside a named bound (`..=CAP`).
    - Use `widens_to(Target)` for zero-cost `From` / `.widen()` along sealed
        numeric and index `Implies` edges between domains sharing the same
        integer carrier type (convert across integer widths explicitly via
        `try_new`); invalid or cross-carrier widenings fail `cargo check`
        and `cargo build`. Out-of-range `const_new::<N>()` (and duration
        `const_from_*::<N>()`) checks are post-monomorphization errors reported
        by `cargo build` and `cargo test` when instantiated, whereas
        `cargo check`, Clippy, rust-analyzer, and unreachable dead private code
        do not evaluate them.
        For `Duration` domains (e.g. `RetryBackoff` -> `RequestTimeout` in
        example 03), convert with
        `RequestTimeout::try_new(delay.into_inner())`, or import
        `verin::DomainType` and call
        `delay.into_refined().try_weaken().map(RequestTimeout::from_refined)`.
1. **Finite closed sets:** Use `#[verin::closed_set]` with
    `#[verin(wire = "...")]` on unit enums. Pair with `TotalMap<K, V>` for
    total, panic-free indexed tables over every variant. Add `manual_proptest`
    when supplying a custom `Arbitrary` impl (or `no_proptest` to omit
    `Arbitrary`).
1. **Strings & relative paths:** Put ingress canonicalizers inside
    `normalize(...)` (`trim`, `trim_ascii`, `ascii_uppercase`,
    `ascii_lowercase`) and pure checks after (`chars(N)` / `chars(min..=max)`,
    `bytes(N)` / `bytes(A | B)` / `bytes(min..=max)`, `non_empty`,
    `each_char(...)` including `ascii_hexdigit`, `ascii_hexdigit_lower`,
    `ascii_hexdigit_upper`, top-level `printable_line`, `normal_relative_path`,
    `predicate(Custom)`). Add `borrowed = NameRef` for a zero-`unsafe` borrowed
    view (`as_domain_ref()`), `manual_proptest` when writing a custom
    `Arbitrary` impl (or `no_proptest` to omit `Arbitrary`), and `error_copy`
    to make the generated error `Copy + Hash`. A custom
    predicate error must implement `Debug`, `Clone`, `PartialEq`, `Eq`, and
    `Display`, plus `Copy` and `Hash` with `error_copy` (`core::error::Error`
    is not required). Declare both the predicate and its error at least as
    visible as the domain (or Rust reports `E0446`; a `pub` type in a private
    module suffices for a `pub` domain). After `chars` or `bytes` with a
    positive literal minimum, the macro drops a redundant `non_empty`; a named
    minimum alone leaves the trailing check and its `Empty` variant in place.
    Stacked length and character-width clauses that admit no valid string are
    rejected at compile time (positional trim or path interactions may still
    defer to `try_new`).
1. **Durations:** Use literal units (`ns`, `us`, `ms`, `s`, `m`, `h`, `d`) such
    as `#[verin::domain(250ms..=30s)]`. Bounds covering every duration keep
    their errors, including `BelowMin` for `0ms..` and `AboveMax` for an
    inclusive ceiling at `Duration::MAX`.
1. **Collections:** Use `len(N)` / `len(min..=max)` + optional `distinct` /
    `distinct_by(Item::key)` on `Vec<T>`, or `len_entries(N)` /
    `len_entries(min..=max)` on `BTreeMap<K, V>`, including generic collection
    domains such as `pub struct BoundedItems<T>(Vec<T>);` and
    `pub struct BoundedTable<K, V>(BTreeMap<K, V>);`. Unlike string domains
    (which run checks in declared order), collection domains always check
    `len(...)` before `distinct` / `distinct_by` regardless of attribute order
    so length caps bound work and match streaming `serde` caps. Map domains and
    model fields keep the length error even when the range covers every possible
    size (such as `0..=2` on `bool` keys, or `0..=1` on `()` keys with
    `no_serde`). A positive
    literal vector minimum gives `.first()` and `.last()` returning `&T`; for
    a positive named minimum, import `verin::DomainType` and call them on
    `.as_refined()`. Only a literal cap of zero or one removes the `Duplicate`
    error of `distinct` and `distinct_by` (elements then need no `Ord` for
    `distinct`, while the key of `distinct_by` still needs it). Infallible
    `#[derive(Clone)]` on `distinct_by` requires `Copy` items so cloning cannot
    alter key projections; for non-`Copy` items, omit `Clone` and call
    `try_clone()`. `len_entries`
    map keys require `Ord` across all feature sets, `BTreeMap` keys in
    `serde`-emitting models and collection domains reject non-JSON-encodable
    key types (`Option`, tuples, `Vec`, arrays, sets, maps, `Result`, `()`,
    `Duration`, and `#[verin::model]`) across all feature sets unless
    `no_serde`, `manual_serde`, or inactive `serde_cfg(...)` is set, and
    `distinct` vector
    elements require `WireInjective` across all feature sets unless `no_serde`
    or `manual_serde` is set (a `manual_serde` element inside a default
    `distinct` vector needs a handwritten `WireInjective` impl).
1. **Multi-field models:** Use `#[verin::model]` with private fields, optional
    single-clause inline `#[verin(...)]` constraints (supported inline clauses:
    integer literal ranges, `len`, `len_entries`, `chars`, `bytes`, `non_empty`,
    and `chrono::NaiveDate` literal ranges such as
    `#[verin(2025-01-01..=2035-12-31)]`), and optional struct-level
    cross-field checks. For any other domain clause (`http_url`, `uuid_v4`,
    `uuid_v7`, float or `Decimal` ranges, `Duration` ranges, `distinct`,
    `distinct_by`, `normalize`, `each_char`, `finite`, `printable_line`,
    `normal_relative_path`, `index_below`, `max_scale`, `predicate`, or
    multi-clause stacks), define a `#[verin::domain(...)]`
    newtype and use it as the field type. In plain Rust (without Verus
    `#[verifier::type_invariant]`), the defining module and its descendant
    modules are inside the trust boundary of a `#[verin::model]`: private
    fields prevent modules outside that subtree from mutating fields directly,
    while methods inside the defining module or its descendants that modify
    inline-constrained or cross-field-checked fields must rebuild and
    revalidate through `try_new` (including methods that take `self` and return
    `Result<Self, _>`, rather than mutating fields via `&mut self` or
    constructing a struct literal directly). Inline `#[verin(...)]` constraints
    are not supported on `Option<T>` fields; wrap the inner value in a
    `#[verin::domain(...)]` type and use `Option<Domain>`. Unconstrained model
    fields and collection
    elements/keys/values enforce feature-additive acceptance across all Cargo
    feature sets: wrap raw foreign boundary carriers (`rust_decimal::Decimal`,
    `uuid::Uuid`, `url::Url`) in a `#[verin::domain(...)]` newtype —
    `chrono::NaiveDate` accepts either a `#[verin::domain(...)]` newtype or an
    inline date-literal range (or opt out with `no_proptest, no_schemars`), and
    use owned types (`String`, `Box<str>`,
    `Cow<'static, str>`) instead of borrowed references (`&T` or borrowed
    domain views; or opt out with `no_proptest, no_serde`, adding `no_schemars`
    for borrowed domain views). Inline integer
    ranges and `len`, `len_entries`,
    `chars`, and `bytes` require literal bounds; for named constants, define a
    domain with that constraint and use it as the field type. Models composed
    solely of already-validated `verin`
    domain types (no inline `#[verin(...)]` or `#[verin::check]` clauses)
    expand directly to infallible `new(...)` constructors, getters,
    `into_parts()`, strict `serde`, `schemars`, `proptest`, and Verus
    `spec_<field>` accessors (with no `type_invariant` of their own). For
    checked models:
    - `#[verin::check(Variant, "message", exec = Self::check_fn)]` validates
        borrowed fields *before* constructing `Self` and embeds
        `CheckedModelSeal`, allowing derived `Copy`/`Clone` in plain Rust only
        when every field is `Copy` (add `spec = Self::spec_fn` for Z3-verified
        `#[verifier::type_invariant]` models under Verus, where an explicit
        `#[derive(Clone)]` without `Copy` synthesizes a verified `Clone` impl).
    - `#[verin::check(Variant, "message", Self::predicate_fn)]` validates
        `&Self` and embeds a `!Clone`/`!Copy` seal (`SelfRefModelSeal`) so a
        rejected candidate cannot escape via `Copy` or derived `Clone` (module
        code still has normal Rust private-field access). When a model mixes
        borrowed-field checks with any `&Self` check, it embeds
        `SelfRefModelSeal` and constructs the candidate before running
        cross-field checks.
    - Call `try_new(...)` for fail-fast construction.
    - Call `try_new_all(...)` (default cap 64) or
        `try_new_all_capped(max_errors, ...)` (effective minimum 1) to collect
        a non-empty, bounded `ValidationReport<ModelError>` in two phases:
        field errors first, then cross-field checks only when all fields pass.
1. **Foreign boundary carriers:** Use `finite`, closed two-sided float
    (`f32`/`f64`, e.g. `0.0..=1.0`; float bounds must be written as decimal
    literals without scientific notation and reduce to an exact fraction whose
    numerator fits `i64` and denominator fits `u64`, so magnitudes stay below
    about `9.2e18` and very long or very small bounds may be refused; bounds
    are widened to nearest-even `f64`, and `f32` intervals round strictly
    inward relative to those `f64` bounds so every accepted `f32` lies inside
    the nearest-even `f64` interval `min_f64 <= f64::from(x) <= max_f64` — for
    example, `0.1..=0.3` admits
    `0.1_f32..=0.29999998_f32` because `f64::from(0.3_f32) > 0.3`, and
    `0.7..=0.9` admits `0.70000005_f32..=0.9_f32` because
    `f64::from(0.7_f32) < 0.7`, with out-of-range errors reporting the `f64`
    bound and, when the bound is not exactly representable as `f32`, the
    effective `f32` endpoint) and `Decimal` ranges
    (`lo..=hi`, e.g.
    `0.00..=1000000.00, max_scale = 2`; `max_scale` checks
    `value.normalize().scale()` so trailing zeros such as `1.230` or `1.0`
    are ignored while preserving the stored `Decimal`; half-open ranges such as
    `0.5..` or `..=10.0` are rejected, unlike integer and `Duration` domains;
    both float and `Decimal` domains strictly reject negative zero `-0.0` /
    `-0.00` via `IsNegZero` across `try_new`, `FromStr`, `serde`, and
    `proptest` generators; generated numeric `FromStr` and `Decimal` wire
    string decoding require canonical lexical text—rejecting leading `+`,
    leading zeros such as `05`/`00.5`, missing digits `.2`/`1.`, scientific
    notation `2e-1`/`5e-1`, float trailing zeros `0.20`/`0.0`/`1.0`, and
    negative zero `-0`/`-0.0`/`-0.00` while preserving positive `Decimal`
    trailing-zero scale like `0.50` — note `serde_json` passes unquoted
    `i64`/`u64` integers to `Decimal` exactly, while unquoted fractions,
    exponents, and out-of-range integers pass through `f64`, and quoted JSON
    strings bypass `f64`;
    `Decimal` uses a 96-bit signed mantissa (28–29 decimal digits depending on
    magnitude; some 29-digit integers are exact while larger integers overflow)
    with maximum scale 28 where fixed-point strings with more than 28
    fractional digits or coefficients exceeding 96 bits still round in
    `Decimal::from_str`, so require exact representability with
    `Decimal::from_str_exact` before calling `try_new` when strict exact
    monetary ingress is required), `http_url` (`Url`),
    `uuid_v1` / `uuid_v3` / `uuid_v4` / `uuid_v5` / `uuid_v6` / `uuid_v7` /
    `uuid_v8` (`uuid::Uuid`), `DateInRange` / `DateAtLeast` / `DateAtMost`
    (`chrono::NaiveDate`, or ISO date ranges `lo..=hi`, `lo..`, `..=hi` in
    `#[verin::domain]` and `#[verin::model]`),
    `RegexPattern` / `MatchesRegex` (`regex` feature; requires the leftmost
    match of `P::regex()` to span `0..value.len()`, so anchor every pattern
    with `\A(?:...)\z` for overlapping alternations like `a|ab` and lazy
    quantifiers like `a+?`), and `NormalizeNfc` / `IsNfc` (`unicode` feature).

## 2. Boundary & Ecosystem Integrations

- **Size-limited `serde`:** Enable `features = ["serde"]`; combining `serde`
    with `chrono`, `decimal`, `url`, or `uuid` enables carrier serde
    automatically (`chrono-serde`, `decimal-serde`, `url-serde`, and
    `uuid-serde` remain as convenience aliases; enable `rust_decimal/std` or
    `chrono/core-error` if propagating parse errors as `Box<dyn Error>`).
    Bounded string deserializers reject oversized inputs before copying; when a
    string domain uses `normalize(...)`, deserialization allows at most 64
    bytes or characters of pre-normalization slack beyond the configured length
    limit (rejecting excessively padded inputs up front), whereas in-memory
    `try_new` and `try_from` have no pre-normalization slack limit. Bounded
    collection and `#[verin::model]` deserializers materialize at most
    `MAX` items/keys and reject the `MAX + 1`-th item, key, or
    unknown/duplicate field before domain `try_new` runs. For maps with
    normalized or scale-sensitive (`Decimal`) keys, use a bounded map domain or
    field (`len_entries`) so duplicate aliases are rejected at ingress rather
    than silently overwritten by ordinary `BTreeMap` deserialization.
    Models serialize as maps in human-readable formats, so `csv` cannot write
    a model as a row (use a plain Serde row struct instead). `csv` can read a
    model from a file with a header row, but not from headerless rows, and
    `quick-xml` requires `to_string_with_root` for a root-level model.
    Models require every field key on the wire, including `Option<T>` fields
    (written explicitly as `null` in JSON/YAML so omissions never silently
    become `None`). Because TOML has no `null` and omits `None` fields during
    serialization, models with `Option` fields set to `None` cannot round-trip
    through TOML.
    `distinct` vectors require `WireInjective` elements across all Cargo
    feature sets (unless `no_serde` or `manual_serde` is set; a `manual_serde`
    element inside a default `distinct` vector needs a handwritten
    `WireInjective` impl), excluding lossy representations
    such as `Option<Option<T>>`, `Option<()>`, a raw `url::Url` (use an
    `http_url` domain), and arbitrary skipped-field structs at compile time
    (single-layer `Option<T>` works when `T: NonNullWire`). Models and
    concrete collection domains also reject `Option<Option<T>>`, `Option<()>`,
    `Option<PhantomData<T>>`, and `Option` over derived
    `#[derive(verin::Value)]` unit structs (directly or nested in containers,
    including through built-in `Box`/`Cow`/`Refined` wrappers and single-field
    derived tuple structs; generic collection domains propagate the flag to
    enclosing models) across all Cargo feature sets unless `no_serde`,
    `manual_serde`, or an inactive `serde_cfg(...)` is set; use a tagged enum
    instead (plain `()`, `PhantomData<T>`, derived unit structs, and braced
    structs remain lossless).
    Use `distinct_by(Item::key)` in memory even when `serde` is enabled; pass
    `distinct_by(Item::key, wire_key_preserving)` for generated codecs only
    when equal keys remain equal and distinct keys remain distinct across
    encoding and decoding under every supported format and feature set.
    For JSON round trips, wrap raw `f32` and `f64` fields, vector elements, and
    map values in a `#[verin::domain(finite)]` or bounded float newtype, using
    `Option<Score>` with a finite `Score` for nullable fields (`serde_json`
    writes NaN and infinities as `null`, which fails on required floats and
    silently decodes as `None` on optional floats, while missing keys still
    fail).
    Downstream crates round-tripping singleton or 1-ULP-tight `f64` domains
    through `serde_json` must enable `serde_json/float_roundtrip` so JSON float
    parsing does not shift a valid singleton by 1 ULP outside its bounds.
    Enable it in `serde_json::Value` relays too; rewriting the number can
    otherwise move an `f32` endpoint outside its schema.
    Custom `DeserializeRule` impls must declare `const CAP_POLICY: CapPolicy`.
    For manual capped deserialization on custom types, reuse the helpers in
    `verin::serde_caps` (`deserialize_capped_string`, `deserialize_capped_vec`,
    `deserialize_capped_map`).
- **Workspace feature-unification controls:** When a Cargo workspace unifies
    `verin/serde` or `verin/schemars` across crates that do not depend on
    `serde` or `schemars`, annotate `#[verin::domain(...)]`,
    `#[verin::closed_set(...)]`, or `#[verin::model(...)]` with `no_serde`,
    `manual_serde`, `no_schemars`, `manual_schemars`,
    `serde_cfg(feature = "...")`, or `schemars_cfg(feature = "...")` to opt
    out, supply handwritten `serde`/`schemars` impls, or gate generated impls
    on a crate-local feature. Types omitting generated `serde` (`no_serde`,
    inactive `serde_cfg(...)`, or `distinct_by` without `wire_key_preserving`)
    or `JsonSchema` (`no_schemars`, inactive `schemars_cfg(...)`, or borrowed
    domain views) require matching `no_*`, `manual_*`, or `*_cfg(...)` on any
    enclosing model or collection; use `manual_serde` / `manual_schemars` on a
    type with handwritten impls to keep it usable in default models and
    collections (generic `manual_*` collections clear their own
    `VALUE_FLAG_NO_*` bit — plus `VALUE_FLAG_LOSSY_OPTION` and
    `VALUE_FLAG_NON_JSON_MAP_KEY` for `manual_serde` — on behalf of their
    elements and own any element bounds their handwritten impls need, while raw
    foreign carriers and borrowed elements still require a concrete collection
    or enclosing opt-out). On non-generic declarations (`domain`, `closed_set`,
    `model`,
    and concrete collections), `manual_serde`, `manual_schemars`, and
    `manual_proptest` verify the promised trait at the declaration site only
    when the matching `verin` Cargo feature (`serde`, `schemars`, or
    `proptest`) is enabled (generic collections defer trait checking until
    use), because `verin` cannot name that external trait without its feature.
    Never gate a handwritten `manual_*` impl behind a crate-local optional
    feature, or workspace feature unification enabling `verin/serde`,
    `verin/schemars`, or `verin/proptest` will fail to compile when that local
    feature is off: use `serde_cfg(feature = "...")` /
    `schemars_cfg(feature = "...")` for crate-feature-gated generated impls,
    and for `manual_proptest` (no `proptest_cfg`), keep the handwritten
    `Arbitrary` impl and `proptest` dependency available whenever
    `verin/proptest` can be enabled.
- **OpenAPI / JSON Schema:** Enable `features = ["schemars"]`. Domain types
    (numeric, string, path, float, decimal, URL, UUID, duration, collection,
    closed-set) and `#[verin::model]` structs implement `schemars::JsonSchema`
    honoring `generator.contract()`: `Contract::Serialize` emits canonical
    outputs, and for normalizing string domains (`normalize(...)`),
    `Contract::Deserialize` (the default) emits a sound pre-normalization JSON
    Schema admitting raw wire inputs (widening ASCII case classes, wrapping
    trimmed patterns linearly without superlinear backtracking, and expanding
    `maxLength` by the 64-unit pre-normalization slack limit for bounded
    trimming while case-only normalization keeps the canonical maximum and
    uncapped trimming omits `maxLength`), while `DomainType::schema()` stays
    canonical. Generated JSON Schemas emit strict closed objects for models,
    exact `"const"` for singleton dates, `anyOf` exact-length branches for
    discrete ASCII lengths, `propertyNames` for constrained map keys
    (exact-or-drop: emitted only when every constraint on the key schema
    translates faithfully — string schemas, self-contained string unions,
    plain `bool`, and integer schemas using
    `minimum`/`maximum`/`exclusiveMinimum`/`exclusiveMaximum`/`const`/`enum`/
    exact `not` exclusions — and omitted whenever untranslatable keywords such
    as `multipleOf`, integer combinators, or untyped string constraints appear,
    never emitting partial constraints), `{"type": ["string", "number"]}`
    without numeric bounds for `Decimal` domains (because `rust_decimal`
    accepts both wire forms depending on `serde` features and JSON numbers are
    IEEE-754 binary floats), `format: "uuid"` for RFC 9562
    UUIDs, `format: "date"` for 4-digit RFC 3339 dates (range-constrained
    `NaiveDate` decoding requires canonical ISO-8601 / RFC 3339 wire text
    matching `NaiveDate`'s serialization with a 13-byte decode limit, rejecting
    lenient whitespace, unpadded months/days, and `+YYYY` forms so every
    accepted wire string satisfies the schema; bare `NaiveDate` fields keep
    `chrono`'s lenient parser), and `minLength: 1` /
    `maxLength: 2048` / `pattern: "^https?://"` for HTTP URLs; `http_url`
    decoding requires a lowercase `http://` or `https://` prefix, no trailing
    ASCII space, and no ASCII control bytes `0x00..=0x1F` or `0x7F`, so every
    accepted wire string satisfies the schema while the schema conservatively
    over-approximates trailing spaces, control bytes, userinfo, fragments,
    unparseable URLs, and non-ASCII inputs under 2,048 characters that exceed
    2,048 UTF-8 or percent-encoded bytes. For `each_char(...)`, the generated
    JSON Schema pattern is exact for ASCII characters, while any non-ASCII
    literal widens the schema pattern to accept every non-ASCII Unicode scalar
    (Rust `try_new` and `Deserialize` still enforce the exact literal set).
    Note that wire equality (e.g. `"1.0"` vs `"1.00"` for `Decimal`) and
    decode-only or approximated constraints — trim, NFC, relative path,
    non-singleton dates, `distinct_by`, `Duration` domain ranges (schema emits
    plain `secs`/`nanos` without bounds), `MatchesRegex` (unconstrained string
    schema), `bytes(...)` clauses (JSON Schema counts characters rather than
    UTF-8 bytes), `#[verin::check]` model invariants (absent from schema), and
    the conservative `http_url` superset — remain enforced by `try_new` /
    `Deserialize`. Plain (unannotated) model fields delegate to `schemars`' own
    schema, which remains a sound superset of valid canonical
    JSON-representable (finite) outputs (plain `f32`/`f64` non-finite values
    cannot serialize to JSON) but can accept payloads decoding refuses
    (integers 32 bits or wider without `maximum`, `f32` overflow values, extra
    keys on `Result` variants and plain `Duration` fields, `Duration`
    `nanos >= 1_000_000_000` on plain fields, and unannotated `BTreeMap` key
    length bounds); `Duration` decoding (both domains and plain model fields)
    accepts only canonical `{"secs": S, "nanos": N}` objects with
    `N < 1_000_000_000` in human-readable formats (rejecting overflow `nanos`
    and `[secs, nanos]` arrays) and 2-element `(secs, nanos)` sequences with
    `nanos < 1_000_000_000` in compact non-human-readable codecs (matching
    `#[verin::model]`); `Duration` domain schemas accept only canonical
    `{"secs": S, "nanos": N}` objects with `N < 1_000_000_000`. Integer schemas
    emit `{"type": "integer"}`, which JSON
    Schema validates by numeric value (accepting `5.0`, `5e0`, and `-0`), while
    decoding additionally requires an integer literal such as `5`. Raw
    collection elements, keys, and values inherit their `schemars` formats;
    with `chrono04` or `url2`, strict
    format checks can reject a valid `NaiveDate` in year `+10000` or a `Url`
    ending in a bare `%`, so treat `format` as an annotation in that case.
- **Constructive property testing:** Enable `features = ["proptest"]`. The
    macro skips `Arbitrary` for custom string predicates, non-ASCII-only
    alphabets, and paths restricted to characters such as `.` and `:`. It checks
    the alphabet before applying length limits; use
    `verin::testing::str_domain_strategy::<T>()` explicitly for cases like a
    single `é` or a path restricted to `...` or `:`. Built-in scalar,
    ASCII/Unicode string, discrete-length, `normal_relative_path`, and RFC 9562
    UUID strategies—as well as collection and plain-model strategies whose
    child strategies do not filter or reject—sample constructively with zero
    `proptest` local rejects; `distinct` and `distinct_by` collections retry
    colliding elements internally without `proptest` local rejects, with higher
    generation cost near saturation. Multi-field `#[verin::model]` types with
    `#[verin::check]` filter generated candidate tuples until cross-field
    checks pass (and outer plain models or collections containing them share
    the same runner's local-reject budget): under `proptest`'s default 256-case
    configuration, the local-reject budget aborts at roughly a 1-in-256
    acceptance rate, and filtering can stall shrinking or concentrate values
    near field edges when checks are rare, so use `manual_proptest` for rare
    cross-field checks. Use `manual_proptest` when supplying a custom
    `Arbitrary` so the type stays usable in default models and collections, or
    `no_proptest` to omit `Arbitrary`, which requires `no_proptest` or
    `manual_proptest` on any enclosing model or collection (generic
    `manual_proptest` collections clear only `VALUE_FLAG_NO_PROPTEST` on behalf
    of their elements and own any element bounds their handwritten impl needs,
    while raw foreign carriers and borrowed elements still require a concrete
    collection or enclosing opt-out). Use
    `verin::testing::assert_boundaries::<MyDomain>()` and
    `verin::testing::prop_total(...)` to run the supplied strategy (panicking
    on either a failing check or an aborted/empty strategy).
- **Optional Verus formal verification:** Wrap functions, `impl` blocks,
    `struct`s, `enum`s, `const`s, `type` aliases, or `ghost struct`s with
    `verin::verus! { ... }` (including `while` / `for` / `loop` specification
    clauses `invariant`, `ensures`, and `decreases`). Under plain `cargo`,
    specs, loop clauses, ghost structs, `proof { ... }` blocks, and the
    statements `let ghost`, `let tracked`, `assert(...)`, `assume(...)`,
    `reveal(path)`, `reveal_with_fuel(path, fuel)`, `hide(path)`, and
    `broadcast use` are stripped (so `reveal`, `reveal_with_fuel`, and `hide`
    are reserved directive names when called with a plain path argument), and
    unqualified `Ghost(...)` / `Tracked(...)` calls and irrefutable binding
    patterns are reserved for the Verus wrappers and erased to `::assume_new()`
    / `Ghost { .. }` (or `Tracked { .. }`); qualify a user-defined variant with
    its path (such as `Kind::Ghost(x)`) to match or bind its payload. Deprecated
    `ghost` and `tracked` field modifiers on exec structs and enums are rejected
    at compile time (use `Ghost<T>` / `Tracked<T>` fields or a `ghost struct` /
    `ghost enum` instead), and Verus `matches`, `&&&`, and `|||` in exec code
    are rejected with a compile error (use `core::matches!(...)` / `if let`,
    `&&`, and `||` instead).
    Without the `verus` feature, `verin` pulls zero `vstd` dependency. Under
    `cargo verus verify` (with `features = ["verus"]`), Verus-eligible
    `#[verin::domain]` and `#[verin::model]` (`exec = ..., spec = ...`)
    declarations automatically carry `#[verifier::type_invariant]` and `View` /
    `spec_<field>` accessors into caller proofs. A model without rules emits
    only the accessors and each field type keeps its own invariant, so module
    functions can borrow fields with `&mut`. `#[verin::closed_set]` provides
    `View` and index proofs instead. Integer domains, closed sets, and models
    that derive `PartialEq` also state what `==` means: equal views, equal
    variants, or equal fields (for models whose fields are unqualified
    integers, `bool`, `char`, `String`, or `Option`/`Vec` thereof; otherwise
    implement `vstd::std_specs::cmp::PartialEqSpecImpl` under
    `#[cfg(verus_keep_ghost)]`). For string and `Vec` domains compare
    `as_inner()`; for `Vec` this needs an element type whose `==` has such a
    specification. Verus states nothing about `==` on `BTreeMap`. Because Verus
    does not assume 64-bit `usize`, Verus-verified `usize` length and index
    bounds (`index_below`, `len`, `len_entries`, `chars`, and `bytes`) must stay
    strictly below `2^32`; bounds `>= 2^32` or `usize::MAX` const paths fail
    Verus verification while bounds `< 2^32` verify. Non-eligible
    shapes (floats, durations, UUIDs, Unicode `trim`, `distinct_by`, and
    `predicate(..)`) fall back cleanly to plain Rust outside `verus!`, so
    referencing them inside `verin::verus!` causes Verus to report them as
    ignored (`"declared outside the verus! macro"`). For a custom rule that
    Verus needs to reason about, use a single-field `#[verin::model]` with
    `#[verin::check(Variant, "message", exec = f, spec = g)]` instead of
    `predicate(..)` (serialized as a single-field object). Write canonical
    `derive` and
    `Clone`/`Copy`/`PartialEq` paths (`#[derive(Clone)]`,
    `core::clone::Clone`, `core::marker::Copy`, or `core`/`std` prelude paths)
    so verified non-`Copy` `Clone` rewriting matches plain Rust exactly.

## 3. Hard Guardrails (What `verin` Rejects at Compile Time)

- Public inner fields on `#[verin::domain]` or `#[verin::model]` structs.
- Invariant-bypassing `#[derive(Default)]` on `#[verin::model]` or
    `#[verin::domain]`, and `#[derive(Deserialize)]`, `#[derive(Serialize)]`,
    or `#[derive(JsonSchema)]` on `#[verin::model]`, `#[verin::domain]`, or
    `#[verin::closed_set]` (enable `verin`'s `serde` / `schemars` features
    instead; `#[verin::domain]` accepts a user `#[derive(Serialize)]` under
    `no_serde`, `manual_serde`, or an inactive `serde_cfg(...)`). Always place
    `#[verin::domain]`, `#[verin::closed_set]`, and `#[verin::model]` as the
    outermost attribute above any `#[derive(...)]`.
- Interior mutability carriers (`Cell`, `RefCell`, `Mutex`) and ordinary
    hand-written `impl verin::Value` blocks (sealed behind the macro-only
    `#[doc(hidden)]` `verin::__private::ValueSeal` hook; use
    `#[derive(verin::Value)]` and never implement the hidden seal manually), or
    mismatched carrier types on string/duration domains.
- Inverted bounds (`10..=5`, `chars(5..=2)`, `index_below(0)`, out-of-width
    literals like `..=300` on `u8`).
- Built-in normalizers placed inside `And` / `Or`, which require `Predicate`
    (a user type implementing both traits still runs only its `Predicate` check
    there).
- Unsound `widens_to(Target)` edges (caught by `cargo check` and `cargo build`),
    and out-of-range `const_new::<N>()` / `const_from_*::<N>()` constants
    (post-monomorphization errors reported by `cargo build` / `cargo test` when
    the call is instantiated, not by `cargo check`, Clippy, rust-analyzer, or
    dead private code).
- Duplicate `#[verin(wire = "...")]` strings on `#[verin::closed_set]`.
