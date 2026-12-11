//! Core Cargo, Verus, Kani, consumer, documentation, and opt-in assurance tasks.

use std::env;
use std::path::Path;

use crate::cmd::{TempDirGuard, run_output, run_status, verus_env};
use crate::{coverage, examples, llms_full, shell_lint, verify};

const FUZZ_TOOLCHAIN: &str = "nightly-2026-12-09";
const MSRV_TOOLCHAIN: &str = "1.85.0";

const FUZZ_TARGETS: &[&str] =
    &["fuzz_serde_streaming", "fuzz_schema_oracle", "fuzz_path_and_url", "fuzz_macros_no_panic"];

/// Fast type-check across workspace and `xtask`.
pub fn check(repo_root: &Path) -> Result<(), String> {
    run_status(
        "cargo",
        &["check", "--all-features", "--all-targets", "--workspace"],
        &[],
        &[],
        Some(repo_root),
    )?;
    run_status(
        "cargo",
        &["check", "--all-targets", "--manifest-path", "xtask/Cargo.toml"],
        &[],
        &[],
        Some(repo_root),
    )
}

/// Rustfmt check across workspace and `xtask`.
pub fn fmt_check(repo_root: &Path) -> Result<(), String> {
    run_status("cargo", &["fmt", "--all", "--", "--check"], &[], &[], Some(repo_root))?;
    run_status(
        "cargo",
        &["fmt", "--manifest-path", "xtask/Cargo.toml", "--", "--check"],
        &[],
        &[],
        Some(repo_root),
    )
}

/// Clippy lint gate across workspace (`--all-features` & `--no-default-features`) and `xtask`.
pub fn lint(repo_root: &Path) -> Result<(), String> {
    run_status(
        "cargo",
        &["clippy", "--all-features", "--all-targets", "--workspace", "--", "--deny", "warnings"],
        &[],
        &[],
        Some(repo_root),
    )?;
    run_status(
        "cargo",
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
        Some(repo_root),
    )?;
    run_status(
        "cargo",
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
        Some(repo_root),
    )
}

/// Runs unit, integration, and doc tests across all-features, no-default-features, and `xtask`.
pub fn test(repo_root: &Path, skip_ui: bool) -> Result<(), String> {
    if skip_ui {
        run_status(
            "cargo",
            &["test", "--all-features", "--workspace", "--", "--skip", "compile_fail_guards"],
            &[],
            &[],
            Some(repo_root),
        )?;
    } else {
        run_status("cargo", &["test", "--all-features", "--workspace"], &[], &[], Some(repo_root))?;
    }
    run_status(
        "cargo",
        &["test", "--no-default-features", "--workspace", "--", "--skip", "compile_fail_guards"],
        &[],
        &[],
        Some(repo_root),
    )?;
    run_status("cargo", &["test", "--manifest-path", "xtask/Cargo.toml"], &[], &[], Some(repo_root))
}

/// Runs `trybuild` compile-fail and pass UI tests.
pub fn ui_tests(repo_root: &Path) -> Result<(), String> {
    run_status(
        "cargo",
        &["test", "--all-features", "--test", "compile_fail"],
        &[],
        &[],
        Some(repo_root),
    )
}

/// Checks markdown documentation formatting via `mado`.
pub fn docs(repo_root: &Path) -> Result<(), String> {
    let (ok, stdout, stderr) = run_output("git", &["ls-files", "*.md"], &[], Some(repo_root))?;
    if !ok {
        return Err(format!("`git ls-files *.md` failed: {}", stderr.trim()));
    }
    let files: Vec<String> =
        stdout.lines().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned).collect();
    if files.is_empty() {
        return Err("no tracked markdown files found".to_owned());
    }
    let mut args = Vec::with_capacity(files.len() + 1);
    args.push("check".to_owned());
    args.extend(files);
    let status = std::process::Command::new("mado")
        .args(&args)
        .stdin(std::process::Stdio::null())
        .current_dir(repo_root)
        .status()
        .map_err(|e| format!("failed to spawn `mado`: {e}"))?;
    if status.success() { Ok(()) } else { Err(format!("`mado` exited with status {status}")) }
}

/// Verifies rustdoc builds cleanly without warnings.
pub fn doc_build(repo_root: &Path) -> Result<(), String> {
    run_status(
        "cargo",
        &["doc", "--all-features", "--no-deps", "--workspace"],
        &[("RUSTDOCFLAGS", "--deny warnings".to_owned())],
        &[],
        Some(repo_root),
    )
}

fn run_verus_checked(
    repo_root: &Path,
    label: &str,
    args: &[&str],
    envs: &[(&str, String)],
) -> Result<(), String> {
    let (ok, stdout, stderr) = run_output("cargo-verus", args, envs, Some(repo_root))?;
    if !stdout.is_empty() {
        print!("{stdout}");
    }
    if !stderr.is_empty() {
        eprint!("{stderr}");
    }
    if !ok {
        return Err(format!("cargo-verus failed for {label}"));
    }
    if stdout.contains("automatically chose triggers")
        || stderr.contains("automatically chose triggers")
    {
        return Err(format!("ERROR: {label} emitted auto-chosen trigger notes"));
    }
    Ok(())
}

/// Runs Verus formal verification on `verin-core` (`verus`-only and `--all-features`).
pub fn verus_core(repo_root: &Path) -> Result<(), String> {
    let envs = verus_env(repo_root);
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
    let envs = verus_env(repo_root);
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
    let (ok, stdout, stderr) =
        run_output("cargo", &["tree", "--manifest-path", manifest], &[], Some(repo_root))?;
    if !ok {
        return Err(format!("`cargo tree` failed for {label}: {}", stderr.trim()));
    }
    if stdout.contains("vstd") {
        return Err(format!("ERROR: {label} pulled vstd into its dependency tree"));
    }
    Ok(())
}

/// Verifies `plain_consumer` (strict `clippy::restriction`, zero `vstd`) and
/// `no_std_consumer` (`#![no_std]` + `alloc`, zero `vstd`).
pub fn plain_consumers(repo_root: &Path) -> Result<(), String> {
    run_status(
        "cargo",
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
        Some(repo_root),
    )?;
    run_status(
        "cargo",
        &[
            "doc",
            "--document-private-items",
            "--manifest-path",
            "tests/plain_consumer/Cargo.toml",
            "--no-deps",
        ],
        &[("RUSTDOCFLAGS", "--deny warnings".to_owned())],
        &[],
        Some(repo_root),
    )?;
    run_status(
        "cargo",
        &["test", "--manifest-path", "tests/plain_consumer/Cargo.toml"],
        &[],
        &[],
        Some(repo_root),
    )?;
    verify_zero_vstd(repo_root, "plain_consumer", "tests/plain_consumer/Cargo.toml")?;

    run_status(
        "cargo",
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
        Some(repo_root),
    )?;
    run_status(
        "cargo",
        &["doc", "--manifest-path", "tests/no_std_consumer/Cargo.toml", "--no-deps"],
        &[("RUSTDOCFLAGS", "--deny warnings".to_owned())],
        &[],
        Some(repo_root),
    )?;
    run_status(
        "cargo",
        &["test", "--manifest-path", "tests/no_std_consumer/Cargo.toml"],
        &[],
        &[],
        Some(repo_root),
    )?;
    verify_zero_vstd(repo_root, "no_std_consumer", "tests/no_std_consumer/Cargo.toml")
}

/// Verifies all three downstream consumers (`plain_consumer`, `no_std_consumer`, `verus_consumer`).
pub fn consumers(repo_root: &Path) -> Result<(), String> {
    verus(repo_root)?;
    plain_consumers(repo_root)?;
    run_status(
        "cargo",
        &["check", "--lib", "--manifest-path", "tests/verus_consumer/Cargo.toml"],
        &[],
        &[],
        Some(repo_root),
    )?;
    println!(
        "consumers: passed plain_consumer (strict clippy::restriction), no_std_consumer (#![no_std]), verus_consumer (dual-mode plain cargo + Verus), rustdoc, tests, and 0 vstd dependencies"
    );
    Ok(())
}

/// Runs `cargo-deny` supply-chain check.
pub fn deny(repo_root: &Path) -> Result<(), String> {
    run_status("cargo", &["deny", "check"], &[], &[], Some(repo_root))
}

/// Verifies MSRV (1.85.0) on standalone `plain_consumer`.
pub fn msrv(repo_root: &Path) -> Result<(), String> {
    run_status(
        "cargo",
        &["test", "--manifest-path", "tests/plain_consumer/Cargo.toml"],
        &[("RUSTUP_TOOLCHAIN", MSRV_TOOLCHAIN.to_owned())],
        &[],
        Some(repo_root),
    )
}

/// Runs Kani (CBMC) bit-precise model checking for floats, `Duration`, and RFC 9562 UUIDs.
pub fn kani(repo_root: &Path) -> Result<(), String> {
    run_status(
        "cargo",
        &["kani", "--features", "uuid", "--no-default-features", "--package", "verin-core"],
        &[],
        &[],
        Some(repo_root),
    )
}

/// Runs `skills/verin-to-rust` differential property tests and clippy check.
pub fn skill_diff(repo_root: &Path) -> Result<(), String> {
    run_status(
        "cargo",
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
        Some(repo_root),
    )?;
    run_status(
        "cargo",
        &["test", "--manifest-path", "skills/verin-to-rust/tests/Cargo.toml"],
        &[],
        &[],
        Some(repo_root),
    )
}

/// Opt-in workspace mutation testing via `cargo-mutants` with RAII temp cleanup.
pub fn mutants(repo_root: &Path, extra_args: &[String]) -> Result<(), String> {
    let tmp_guard =
        TempDirGuard::create(repo_root.join(format!("target/mutants-tmp-{}", std::process::id())))?;
    let mut args =
        vec!["mutants".to_owned(), "--jobs".to_owned(), "2".to_owned(), "--workspace".to_owned()];
    args.extend_from_slice(extra_args);
    run_status(
        "cargo",
        &args,
        &[("TMPDIR", tmp_guard.path().display().to_string())],
        &["CARGO_TARGET_DIR"],
        Some(repo_root),
    )
}

/// Opt-in Verus proof-mutation testing across `verus_consumer` and `verin-core`.
pub fn verus_mutants(repo_root: &Path, extra_args: &[String]) -> Result<(), String> {
    let envs = verus_env(repo_root);
    let vm_bin = env::var("VERUS_MUTANTS_BIN")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "cargo-verus-mutants".to_owned());

    run_status(
        &vm_bin,
        &["run", "--automatic-only", "--in-place"],
        &envs,
        &[],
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
    run_status(&vm_bin, &args, &envs, &[], Some(repo_root))
}

/// Opt-in diff-scoped per-function isolated coverage/mutation audit via RTI.
pub fn rti(repo_root: &Path, all_functions: bool, extra_args: &[String]) -> Result<(), String> {
    let rti_bin =
        env::var("RTI_BIN").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "rti".to_owned());
    let mut args = Vec::new();
    if all_functions {
        args.push("--all-functions".to_owned());
    }
    args.push("--coverage".to_owned());
    args.extend_from_slice(extra_args);
    run_status(&rti_bin, &args, &[], &[], Some(repo_root))
}

/// Opt-in coverage-guided `cargo-fuzz` differential harnesses.
pub fn fuzz(repo_root: &Path, target: &str, seconds: &str) -> Result<(), String> {
    let targets: Vec<&str> = if target == "all" { FUZZ_TARGETS.to_vec() } else { vec![target] };
    let time_arg = format!("-max_total_time={seconds}");
    let envs = [("RUSTUP_TOOLCHAIN", FUZZ_TOOLCHAIN.to_owned())];
    for t in targets {
        run_status(
            "cargo",
            &["fuzz", "run", t, "--", &time_arg, "-rss_limit_mb=4096"],
            &envs,
            &[],
            Some(repo_root),
        )?;
    }
    Ok(())
}

/// Opt-in coverage-guided `cargo-fuzz` differential harness for `skills/verin-to-rust`.
pub fn skill_fuzz(repo_root: &Path, seconds: &str) -> Result<(), String> {
    let time_arg = format!("-max_total_time={seconds}");
    run_status(
        "cargo",
        &["fuzz", "run", "fuzz-verin-to-rust", "--", &time_arg, "-rss_limit_mb=4096"],
        &[("RUSTUP_TOOLCHAIN", FUZZ_TOOLCHAIN.to_owned())],
        &[],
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
    llms_full::run(repo_root, true)
}

/// Runs the 4-axis 100.00% coverage gate.
pub fn run_coverage(repo_root: &Path) -> Result<(), String> {
    coverage::run(repo_root)
}
