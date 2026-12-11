# `verin` Repository Rules

## Commits & Pull Requests

- When creating, reviewing, or updating commits, follow
    [atomic-changes](https://github.com/dkubb/skills/blob/main/skills/atomic-changes/SKILL.md)
    and
    [git-review](https://github.com/dkubb/skills/blob/main/skills/git-review/SKILL.md).
- When creating, reviewing, or updating pull requests, follow
    [`.github/CONTRIBUTING.md`](.github/CONTRIBUTING.md).

## Tiered Verification Commands

All commands run via `cargo xtask <cmd>` (with thin `just <cmd>` wrappers
locally; CI runs `cargo xtask` directly without `just`):

- **Fast dev loop:** `cargo xtask check`, `cargo xtask lint`,
    `cargo xtask test`, `cargo xtask verify`, `cargo xtask shell-lint`,
    `cargo xtask verus-core`.
- **PR / milestone gates:** `cargo xtask ci`, `cargo xtask coverage`,
    `cargo xtask consumers`, `cargo xtask kani`, `cargo xtask deny`,
    `cargo xtask msrv`, `cargo xtask skill-diff`.
- **Opt-in / scheduled deep checks:** `cargo xtask mutants`,
    `cargo xtask verus-mutants`, `cargo xtask rti` / `rti-all`,
    `cargo xtask fuzz`, `cargo xtask skill-fuzz`. Never wire these into
    `cargo xtask ci` or `.github/workflows/ci.yml`.

## Non-Negotiable Repository Invariants

- **No unsafe code:** Keep `#![forbid(unsafe_code)]` across the workspace,
    consumers, and `xtask`.
- **No Python:** Keep `verin` free of Python scripts; use the self-hosted
    `xtask` crate (using `verin` itself) or minimal strict POSIX/bash wrappers.
- **Coverage:** Maintain 100.00% 4-axis coverage (0 missed regions, functions,
    lines, and branches) with zero `#[coverage(off)]` annotations anywhere.
- **Kernel & TCB discipline:** Keep `Refined::from_proven` strictly confined to
    `crates/verin-core/src/kernel/`, zero `admit`/`assume`/`assume_`/`uninterp`/
    `fndecl`/`verus_verify`/`exec_spec_unverified`/`inline_air_stmt`, zero
    unrecorded Verus TCB attributes outside `docs/verification.md`, zero Verus
    auto-chosen trigger notes, and zero `vstd` in `tests/plain_consumer` and
    `tests/no_std_consumer`.
- **LLM bundle freshness:** Regenerate `llms-full.txt` via
    `cargo xtask llms-full` whenever `README.md`, `skills/verin/SKILL.md`, or
    `examples/*.rs` changes.
- **CI pinning & caching:** Pin GitHub Actions by full commit SHA with version
    comments, verify downloaded binaries by SHA-256, and audit CI logs after
    changes to confirm caches hit without unexpected downloads or recompiles.
