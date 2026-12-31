# Differential Equivalence Verification (`verin` vs. Standalone Rust)

When porting code through the workflow **(a) write/prove in `verin` → (b) port
to standalone Rust → (c) verify**, unit tests on (a) and (b) confirm the cases
you already thought of. Differential testing compares (a) and (b) directly over
inputs you did *not* hand-write.

## Migration-Time Bridge Pattern

1. Keep `verin` temporarily under `[dev-dependencies]` in the destination crate
   while porting.
1. Place a differential test module under `#[cfg(test)]` that passes identical
   inputs into both the `verin` reference type and the standalone Rust type.
1. Assert four parity invariants on every input:
    - **Admission parity:** `verin_ty::try_new(x).is_ok() == standalone::try_new(x).is_ok()`.
    - **Canonical value parity:** When both return `Ok`, their canonical
      representations match (`get()`, `as_str()`, `Display`, serialized JSON).
    - **Rejection-class parity:** When both return `Err`, both fail for the
      same semantic cause (e.g., `BelowMin`, `ByteLen { actual }`,
      `InvalidChar { byte_offset, ch }`, `ParentSegment`).
    - **Wire parity:** Feed **both** canonical re-serialized JSON and arbitrary
      raw unquoted JSON strings directly into `serde_json::from_str` for every
      type (not only structs), catching derive wire-shape differences such as
      positional JSON arrays (`[4, 6]` via `visit_seq`), externally-tagged unit
      enums (`{"economy":null}`), duplicate JSON keys, and `MAX + 1` size
      limits.
1. Run both tiers below until zero counterexamples remain, then remove the
   temporary `verin` dev-dependency and bridge module.

## Two-Tier Input Generation

Use **both** tiers because they find different bug classes:

### Tier 1: Targeted Property Testing (`proptest`)

Property generators target the known valid space and known failure boundaries:

- **Known-good inputs:** Sample from `verin`'s constructive `Arbitrary`
  strategies (`proptest::prelude::any::<VerinType>()`), verifying that the
  standalone port never spuriously rejects a valid domain value.
- **Known-bad & near-boundary inputs:** Explicitly bias toward `min - 1`,
  `max + 1`, `0`, empty strings, whitespace-padded strings, wrong byte vs.
  char lengths, control bytes, non-normal path segments (`.`, `..`, `//`, `\`,
  `C:foo`), duplicate items, and unknown/duplicate JSON keys.

### Tier 2: Coverage-Guided Fuzzing (`cargo-fuzz` / `libFuzzer`)

Property generators only test shapes you explicitly modeled. Coverage-guided
fuzzing mutates arbitrary unstructured bytes (`&[u8]` / `arbitrary::Unstructured`)
guided by branch coverage in *both* implementations to surface edge cases
neither author nor generator anticipated — such as:

- Exotic Unicode whitespace handled differently by `str::trim()` vs. ASCII
  trimming, or multi-byte UTF-8 `chars().count()` vs. `.len()` cliffs.
- Windows drive-letter prefixes (`C:foo`) or DEL (`0x7F`) in relative paths.
- Check ordering differences (e.g., checking length before vs. after invalid
  character scanning when both fail).
- `serde` decode-limit cliffs (`MAX` vs. `MAX + 1` bytes or items) and JSON
  escape expansion.

## Reference Harness in This Repository

See `skills/verin-to-rust/tests/` for a runnable differential harness covering
all five construct families (integers/widening, normalized/hex/path strings,
closed sets + total maps, bounded unique collections, and multi-field models):

- `just skill-diff` — runs the targeted + random `proptest` differential suite.
- `just skill-fuzz` — runs the opt-in coverage-guided `cargo-fuzz` harness
  (`skills/verin-to-rust/tests/fuzz`).
