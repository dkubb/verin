# `verin` Repository Rules

## Commits & Pull Requests

- When creating, reviewing, or updating commits, follow
  [atomic-changes](https://github.com/dkubb/skills/blob/main/skills/atomic-changes/SKILL.md)
  and
  [git-review](https://github.com/dkubb/skills/blob/main/skills/git-review/SKILL.md).
- When creating, reviewing, or updating pull requests, follow
  [`.github/CONTRIBUTING.md`](.github/CONTRIBUTING.md).

## Tiered Verification Commands

- **Fast dev loop:** `just check`, `just lint`, `just test`, `just verus-core`.
- **PR / milestone gates:** `just ci`, `just coverage`, `just consumers`,
  `just deny`, `just msrv`, `just skill-diff`.
- **Opt-in / scheduled deep checks:** `just mutants`, `just fuzz`,
  `just skill-fuzz`. Never wire these into `just ci` or `.github/workflows/ci.yml`.

## Non-Negotiable Repository Invariants

- **No unsafe code:** Keep `#![forbid(unsafe_code)]` across the workspace and
  consumers.
- **No Python:** Keep `verin` free of Python scripts; use Rust / `rust-script`
  or minimal POSIX/bash wrappers.
- **Coverage:** Maintain 100.00% 4-axis coverage (0 missed regions, functions,
  lines, and branches) with zero `#[coverage(off)]` annotations anywhere.
- **Kernel & TCB discipline:** Keep `Refined::from_proven` strictly confined to
  `crates/verin-core/src/kernel/`, zero `admit`/`assume`/`uninterp`, zero
  unrecorded Verus TCB attributes outside `docs/verification.md`, zero Verus
  auto-chosen trigger notes, and zero `vstd` in `tests/plain_consumer`.
- **LLM bundle freshness:** Regenerate `llms-full.txt` via `just llms-full`
  whenever `README.md`, `skills/verin/SKILL.md`, or `examples/*.rs` changes.
- **CI pinning & caching:** Pin GitHub Actions by full commit SHA with version
  comments, verify downloaded binaries by SHA-256, and audit CI logs after
  changes to confirm caches hit without unexpected downloads or recompiles.
