//! Core Cargo, Verus, Kani, consumer, documentation, and opt-in assurance tasks.

use std::path::Path;

use crate::cmd::{
    EnvValue, EnvVar, ExecutablePath, Program, StdinMode, TempDirGuard, TempEntryName, Tool,
    read_env_value, run_output, run_status, verus_env,
};
use crate::{coverage, examples, llms_full, shell_lint, verify};

const FUZZ_TOOLCHAIN: &str = "nightly-2026-12-09";
const MSRV_TOOLCHAIN: &str = "1.85.0";

const FUZZ_TARGETS: &[&str] =
    &["fuzz_serde_streaming", "fuzz_schema_oracle", "fuzz_path_and_url", "fuzz_macros_no_panic"];

fn env_val(raw: &str) -> Result<EnvValue, String> {
    EnvValue::try_new(raw.to_owned()).map_err(|e| format!("invalid environment value `{raw}`: {e}"))
}

fn resolve_custom_program(var: EnvVar, default_bin: &str) -> Result<Program, String> {
    let raw = match read_env_value(var)? {
        Some(v) => v.into_inner(),
        None => default_bin.to_owned(),
    };
    let path = ExecutablePath::try_new(raw)
        .map_err(|e| format!("invalid executable override for `{}`: {e}", var.as_str()))?;
    Ok(Program::Custom(path))
}

/// Fast type-check across workspace and `xtask`.
pub fn check(repo_root: &Path) -> Result<(), String> {
    let cargo = Program::Tool(Tool::Cargo);
    run_status(
        &cargo,
        &["check", "--all-features", "--all-targets", "--workspace"],
        &[],
        &[],
        StdinMode::Inherit,
        Some(repo_root),
    )?;
    run_status(
        &cargo,
        &["check", "--all-targets", "--manifest-path", "xtask/Cargo.toml"],
        &[],
        &[],
        StdinMode::Inherit,
        Some(repo_root),
    )
}

/// Rustfmt check across workspace and `xtask`.
pub fn fmt_check(repo_root: &Path) -> Result<(), String> {
    let cargo = Program::Tool(Tool::Cargo);
    run_status(
        &cargo,
        &["fmt", "--all", "--", "--check"],
        &[],
        &[],
        StdinMode::Inherit,
        Some(repo_root),
    )?;
    run_status(
        &cargo,
        &["fmt", "--manifest-path", "xtask/Cargo.toml", "--", "--check"],
        &[],
        &[],
        StdinMode::Inherit,
        Some(repo_root),
    )
}

/// Clippy lint gate across workspace (`--all-features` & `--no-default-features`) and `xtask`.
pub fn lint(repo_root: &Path) -> Result<(), String> {
    let cargo = Program::Tool(Tool::Cargo);
    run_status(
        &cargo,
        &["clippy", "--all-features", "--all-targets", "--workspace", "--", "--deny", "warnings"],
        &[],
        &[],
        StdinMode::Inherit,
        Some(repo_root),
    )?;
    run_status(
        &cargo,
        &[
            "clippy",
            "--all-targets",
            "--no-default-features",
            "--workspace",
            "--",
            "--deny",
            "warnings",
        ],
        &[],
        &[],
        StdinMode::Inherit,
        Some(repo_root),
    )?;
    run_status(
        &cargo,
        &[
            "clippy",
            "--all-targets",
            "--manifest-path",
            "xtask/Cargo.toml",
            "--",
            "--deny",
            "warnings",
        ],
        &[],
        &[],
        StdinMode::Inherit,
        Some(repo_root),
    )
}

/// Runs unit, integration, and doc tests across all-features, no-default-features, and `xtask`.
pub fn test(repo_root: &Path, skip_ui: bool) -> Result<(), String> {
    let cargo = Program::Tool(Tool::Cargo);
    if skip_ui {
        run_status(
            &cargo,
            &["test", "--all-features", "--workspace", "--", "--skip", "compile_fail_guards"],
            &[],
            &[],
            StdinMode::Inherit,
            Some(repo_root),
        )?;
    } else {
        run_status(
            &cargo,
            &["test", "--all-features", "--workspace"],
            &[],
            &[],
            StdinMode::Inherit,
            Some(repo_root),
        )?;
    }
    run_status(
        &cargo,
        &["test", "--no-default-features", "--workspace", "--", "--skip", "compile_fail_guards"],
        &[],
        &[],
        StdinMode::Inherit,
        Some(repo_root),
    )?;
    run_status(
        &cargo,
        &["test", "--manifest-path", "xtask/Cargo.toml"],
        &[],
        &[],
        StdinMode::Inherit,
        Some(repo_root),
    )
}

/// Runs `trybuild` compile-fail and pass UI tests.
pub fn ui_tests(repo_root: &Path) -> Result<(), String> {
    run_status(
        &Program::Tool(Tool::Cargo),
        &["test", "--all-features", "--test", "compile_fail"],
        &[],
        &[],
        StdinMode::Inherit,
        Some(repo_root),
    )
}

/// Checks markdown documentation formatting via `mado`.
pub fn docs(repo_root: &Path) -> Result<(), String> {
    let out = run_output(&Program::Tool(Tool::Git), &["ls-files", "*.md"], &[], Some(repo_root))?;
    if !out.success {
        return Err(format!("`git ls-files *.md` failed: {}", out.stderr.trim()));
    }
    let files: Vec<String> =
        out.stdout.lines().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned).collect();
    if files.is_empty() {
        return Err("no tracked markdown files found".to_owned());
    }
    let mut args = Vec::with_capacity(files.len() + 1);
    args.push("check".to_owned());
    args.extend(files);
    run_status(&Program::Tool(Tool::Mado), &args, &[], &[], StdinMode::Null, Some(repo_root))
}

/// Verifies rustdoc builds cleanly without warnings.
pub fn doc_build(repo_root: &Path) -> Result<(), String> {
    run_status(
        &Program::Tool(Tool::Cargo),
        &["doc", "--all-features", "--no-deps", "--workspace"],
        &[(EnvVar::RustdocFlags, env_val("--deny warnings")?)],
        &[],
        StdinMode::Inherit,
        Some(repo_root),
    )
}

fn run_verus_checked(
    repo_root: &Path,
    label: &str,
    args: &[&str],
    envs: &[(EnvVar, EnvValue)],
) -> Result<(), String> {
    let out = run_output(&Program::Tool(Tool::CargoVerus), args, envs, Some(repo_root))?;
    if !out.stdout.is_empty() {
        print!("{}", out.stdout);
    }
    if !out.stderr.is_empty() {
        eprint!("{}", out.stderr);
    }
    if !out.success {
        return Err(format!("cargo-verus failed for {label}"));
    }
    if out.stdout.contains("automatically chose triggers")
        || out.stderr.contains("automatically chose triggers")
    {
        return Err(format!("ERROR: {label} emitted auto-chosen trigger notes"));
    }
    Ok(())
}

/// Runs Verus formal verification on `verin-core` (`verus`-only and `--all-features`).
pub fn verus_core(repo_root: &Path) -> Result<(), String> {
    let envs = verus_env(repo_root)?;
    run_verus_checked(
        repo_root,
        "verin-core",
        &["verify", "--features", "verus", "--no-default-features", "--package", "verin-core"],
        &envs,
    )?;
    run_verus_checked(
        repo_root,
        "verin-core (--all-features)",
        &["verify", "--all-features", "--package", "verin-core"],
        &envs,
    )
}

/// Runs Verus formal verification on `tests/verus_consumer`.
pub fn verus_consumer(repo_root: &Path) -> Result<(), String> {
    let envs = verus_env(repo_root)?;
    run_verus_checked(
        repo_root,
        "verus_consumer",
        &["verify", "--manifest-path", "tests/verus_consumer/Cargo.toml"],
        &envs,
    )
}

/// Runs Verus formal verification on both `verin-core` and `tests/verus_consumer`.
pub fn verus(repo_root: &Path) -> Result<(), String> {
    verus_core(repo_root)?;
    verus_consumer(repo_root)
}

fn verify_zero_vstd(repo_root: &Path, label: &str, manifest: &str) -> Result<(), String> {
    let out = run_output(
        &Program::Tool(Tool::Cargo),
        &["tree", "--manifest-path", manifest],
        &[],
        Some(repo_root),
    )?;
    if !out.success {
        return Err(format!("`cargo tree` failed for {label}: {}", out.stderr.trim()));
    }
    if out.stdout.contains("vstd") {
        return Err(format!("ERROR: {label} pulled vstd into its dependency tree"));
    }
    Ok(())
}

/// Verifies `plain_consumer` (strict `clippy::restriction`, zero `vstd`) and
/// `no_std_consumer` (`#![no_std]` + `alloc`, zero `vstd`).
pub fn plain_consumers(repo_root: &Path) -> Result<(), String> {
    let cargo = Program::Tool(Tool::Cargo);
    let deny_docs = [(EnvVar::RustdocFlags, env_val("--deny warnings")?)];
    run_status(
        &cargo,
        &[
            "clippy",
            "--lib",
            "--manifest-path",
            "tests/plain_consumer/Cargo.toml",
            "--",
            "--deny",
            "warnings",
        ],
        &[],
        &[],
        StdinMode::Inherit,
        Some(repo_root),
    )?;
    run_status(
        &cargo,
        &[
            "doc",
            "--document-private-items",
            "--manifest-path",
            "tests/plain_consumer/Cargo.toml",
            "--no-deps",
        ],
        &deny_docs,
        &[],
        StdinMode::Inherit,
        Some(repo_root),
    )?;
    run_status(
        &cargo,
        &["test", "--manifest-path", "tests/plain_consumer/Cargo.toml"],
        &[],
        &[],
        StdinMode::Inherit,
        Some(repo_root),
    )?;
    verify_zero_vstd(repo_root, "plain_consumer", "tests/plain_consumer/Cargo.toml")?;

    run_status(
        &cargo,
        &[
            "clippy",
            "--lib",
            "--manifest-path",
            "tests/no_std_consumer/Cargo.toml",
            "--",
            "--deny",
            "warnings",
        ],
        &[],
        &[],
        StdinMode::Inherit,
        Some(repo_root),
    )?;
    run_status(
        &cargo,
        &["doc", "--manifest-path", "tests/no_std_consumer/Cargo.toml", "--no-deps"],
        &deny_docs,
        &[],
        StdinMode::Inherit,
        Some(repo_root),
    )?;
    run_status(
        &cargo,
        &["test", "--manifest-path", "tests/no_std_consumer/Cargo.toml"],
        &[],
        &[],
        StdinMode::Inherit,
        Some(repo_root),
    )?;
    verify_zero_vstd(repo_root, "no_std_consumer", "tests/no_std_consumer/Cargo.toml")
}

/// Verifies all three downstream consumers (`plain_consumer`, `no_std_consumer`, `verus_consumer`).
pub fn consumers(repo_root: &Path) -> Result<(), String> {
    verus(repo_root)?;
    plain_consumers(repo_root)?;
    run_status(
        &Program::Tool(Tool::Cargo),
        &["check", "--lib", "--manifest-path", "tests/verus_consumer/Cargo.toml"],
        &[],
        &[],
        StdinMode::Inherit,
        Some(repo_root),
    )?;
    println!(
        "consumers: passed plain_consumer (strict clippy::restriction), no_std_consumer (#![no_std]), verus_consumer (dual-mode plain cargo + Verus), rustdoc, tests, and 0 vstd dependencies"
    );
    Ok(())
}

/// Runs `cargo-deny` supply-chain check.
pub fn deny(repo_root: &Path) -> Result<(), String> {
    run_status(
        &Program::Tool(Tool::Cargo),
        &["deny", "check"],
        &[],
        &[],
        StdinMode::Inherit,
        Some(repo_root),
    )
}

/// Verifies MSRV (1.85.0) on standalone `plain_consumer`.
pub fn msrv(repo_root: &Path) -> Result<(), String> {
    run_status(
        &Program::Tool(Tool::Cargo),
        &["test", "--manifest-path", "tests/plain_consumer/Cargo.toml"],
        &[(EnvVar::RustupToolchain, env_val(MSRV_TOOLCHAIN)?)],
        &[],
        StdinMode::Inherit,
        Some(repo_root),
    )
}

/// Runs Kani (CBMC) bit-precise model checking for floats, `Duration`, and RFC 9562 UUIDs.
pub fn kani(repo_root: &Path) -> Result<(), String> {
    run_status(
        &Program::Tool(Tool::Cargo),
        &["kani", "--features", "uuid", "--no-default-features", "--package", "verin-core"],
        &[],
        &[],
        StdinMode::Inherit,
        Some(repo_root),
    )
}

/// Runs `skills/verin-to-rust` differential property tests and clippy check.
pub fn skill_diff(repo_root: &Path) -> Result<(), String> {
    let cargo = Program::Tool(Tool::Cargo);
    run_status(
        &cargo,
        &[
            "clippy",
            "--all-targets",
            "--manifest-path",
            "skills/verin-to-rust/tests/Cargo.toml",
            "--",
            "--deny",
            "warnings",
        ],
        &[],
        &[],
        StdinMode::Inherit,
        Some(repo_root),
    )?;
    run_status(
        &cargo,
        &["test", "--manifest-path", "skills/verin-to-rust/tests/Cargo.toml"],
        &[],
        &[],
        StdinMode::Inherit,
        Some(repo_root),
    )
}

/// Opt-in workspace mutation testing via `cargo-mutants` with RAII temp cleanup.
pub fn mutants(repo_root: &Path, extra_args: &[String]) -> Result<(), String> {
    let dir_name = TempEntryName::try_new(format!("mutants-tmp-{}", std::process::id()))
        .map_err(|e| format!("invalid mutants temp dir name: {e}"))?;
    let tmp_guard = TempDirGuard::create_under(&repo_root.join("target"), &dir_name)?;
    let mut args =
        vec!["mutants".to_owned(), "--jobs".to_owned(), "2".to_owned(), "--workspace".to_owned()];
    args.extend_from_slice(extra_args);
    let tmp_dir = EnvValue::try_new(tmp_guard.path().display().to_string())
        .map_err(|e| format!("invalid TMPDIR value: {e}"))?;
    run_status(
        &Program::Tool(Tool::Cargo),
        &args,
        &[(EnvVar::TmpDir, tmp_dir)],
        &[EnvVar::CargoTargetDir],
        StdinMode::Inherit,
        Some(repo_root),
    )
}

/// Opt-in Verus proof-mutation testing across `verus_consumer` and `verin-core`.
pub fn verus_mutants(repo_root: &Path, extra_args: &[String]) -> Result<(), String> {
    let envs = verus_env(repo_root)?;
    let vm_bin = resolve_custom_program(EnvVar::VerusMutantsBin, "cargo-verus-mutants")?;

    run_status(
        &vm_bin,
        &["run", "--automatic-only", "--in-place"],
        &envs,
        &[],
        StdinMode::Inherit,
        Some(&repo_root.join("tests/verus_consumer")),
    )?;

    let mut args = vec![
        "run".to_owned(),
        "--config".to_owned(),
        ".verus-mutants.toml".to_owned(),
        "--operator".to_owned(),
        "dead-refusal".to_owned(),
        "--operator".to_owned(),
        "drop-requires".to_owned(),
        "--redundancy".to_owned(),
    ];
    args.extend_from_slice(extra_args);
    run_status(&vm_bin, &args, &envs, &[], StdinMode::Inherit, Some(repo_root))
}

/// Opt-in diff-scoped per-function isolated coverage/mutation audit via RTI.
pub fn rti(repo_root: &Path, all_functions: bool, extra_args: &[String]) -> Result<(), String> {
    let rti_bin = resolve_custom_program(EnvVar::RtiBin, "rti")?;
    let mut args = Vec::new();
    if all_functions {
        args.push("--all-functions".to_owned());
    }
    args.push("--coverage".to_owned());
    args.extend_from_slice(extra_args);
    run_status(&rti_bin, &args, &[], &[], StdinMode::Inherit, Some(repo_root))
}

/// Opt-in coverage-guided `cargo-fuzz` differential harnesses.
pub fn fuzz(repo_root: &Path, target: &str, seconds: &str) -> Result<(), String> {
    let targets: Vec<&str> = if target == "all" { FUZZ_TARGETS.to_vec() } else { vec![target] };
    let time_arg = format!("-max_total_time={seconds}");
    let envs = [(EnvVar::RustupToolchain, env_val(FUZZ_TOOLCHAIN)?)];
    let cargo = Program::Tool(Tool::Cargo);
    for t in targets {
        run_status(
            &cargo,
            &["fuzz", "run", t, "--", &time_arg, "-rss_limit_mb=4096"],
            &envs,
            &[],
            StdinMode::Inherit,
            Some(repo_root),
        )?;
    }
    Ok(())
}

/// Opt-in coverage-guided `cargo-fuzz` differential harness for `skills/verin-to-rust`.
pub fn skill_fuzz(repo_root: &Path, seconds: &str) -> Result<(), String> {
    let time_arg = format!("-max_total_time={seconds}");
    run_status(
        &Program::Tool(Tool::Cargo),
        &["fuzz", "run", "fuzz-verin-to-rust", "--", &time_arg, "-rss_limit_mb=4096"],
        &[(EnvVar::RustupToolchain, env_val(FUZZ_TOOLCHAIN)?)],
        &[],
        StdinMode::Inherit,
        Some(&repo_root.join("skills/verin-to-rust/tests")),
    )
}

/// Full local PR verification gate.
pub fn ci(repo_root: &Path) -> Result<(), String> {
    fmt_check(repo_root)?;
    lint(repo_root)?;
    verify::run(repo_root)?;
    shell_lint::run(repo_root)?;
    test(repo_root, false)?;
    examples::run(repo_root)?;
    doc_build(repo_root)?;
    docs(repo_root)?;
    llms_full::run(repo_root, llms_full::LlmsFullMode::Check)
}

/// Runs the 4-axis 100.00% coverage gate.
pub fn run_coverage(repo_root: &Path) -> Result<(), String> {
    coverage::run(repo_root)
}
