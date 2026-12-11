//! Core Cargo, Verus, Kani, consumer, documentation, and opt-in assurance tasks.

use std::path::Path;

use crate::cmd::{
    EnvValue, EnvVar, ExecutablePath, ExtraArgs, Program, RepoRelPath, StdinMode, TempDirGuard,
    TempEntryName, Tool, ToolchainName, read_env_value, run_output, run_status, verus_env,
};
use crate::{coverage, examples, llms_full, shell_lint, verify};

const FUZZ_TOOLCHAIN: &str = "nightly-2026-12-09";
const MSRV_TOOLCHAIN: &str = "1.85.0";

/// Bounded fuzz run duration in seconds (`1..=86_400`, i.e., 1 second to 24 hours).
#[verin::domain(1..=86_400)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FuzzSeconds(u32);

/// Default fuzz run duration (15 seconds).
pub const DEFAULT_FUZZ_SECONDS: FuzzSeconds = FuzzSeconds::const_new::<15>();

/// Closed set of workspace `cargo-fuzz` targets.
#[verin::closed_set]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FuzzTarget {
    #[verin(wire = "fuzz_serde_streaming")]
    SerdeStreaming,
    #[verin(wire = "fuzz_schema_oracle")]
    SchemaOracle,
    #[verin(wire = "fuzz_path_and_url")]
    PathAndUrl,
    #[verin(wire = "fuzz_macros_no_panic")]
    MacrosNoPanic,
}

/// Target selection for `cargo xtask fuzz`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FuzzTargetSelection {
    All,
    Single(FuzzTarget),
}

impl FuzzTargetSelection {
    /// Parses `"all"` or any registered [`FuzzTarget`] wire name.
    pub fn parse(raw: &str) -> Result<Self, String> {
        if raw == "all" {
            Ok(Self::All)
        } else {
            FuzzTarget::parse(raw).map(Self::Single).map_err(|e| {
                let valid: Vec<&str> = FuzzTarget::members().iter().map(|t| t.as_str()).collect();
                format!(
                    "invalid fuzz target `{raw}` ({e}); expected `all` or one of {}",
                    valid.join(", ")
                )
            })
        }
    }
}

/// Scope for `cargo xtask test`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TestScope {
    Full,
    SkipUi,
}

/// Scope for `cargo xtask rti` / `rti-all`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RtiScope {
    DiffScoped,
    AllFunctions,
}

#[verin::domain(len(1..=512), distinct)]
#[derive(Debug, Clone)]
struct TrackedMarkdownFiles(Vec<RepoRelPath>);

#[verin::closed_set]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SubManifest {
    #[verin(wire = "xtask/Cargo.toml")]
    Xtask,
    #[verin(wire = "tests/plain_consumer/Cargo.toml")]
    PlainConsumer,
    #[verin(wire = "tests/no_std_consumer/Cargo.toml")]
    NoStdConsumer,
    #[verin(wire = "tests/verus_consumer/Cargo.toml")]
    VerusConsumer,
    #[verin(wire = "skills/verin-to-rust/tests/Cargo.toml")]
    SkillDiff,
}

#[verin::closed_set]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PlainConsumer {
    #[verin(wire = "plain_consumer")]
    Plain,
    #[verin(wire = "no_std_consumer")]
    NoStd,
}

impl PlainConsumer {
    const fn manifest(self) -> SubManifest {
        match self {
            Self::Plain => SubManifest::PlainConsumer,
            Self::NoStd => SubManifest::NoStdConsumer,
        }
    }
}

#[verin::closed_set]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VerusTarget {
    #[verin(wire = "verin-core")]
    CoreVerusOnly,
    #[verin(wire = "verin-core (--all-features)")]
    CoreAllFeatures,
    #[verin(wire = "verus_consumer")]
    Consumer,
}

fn env_val(raw: &str) -> Result<EnvValue, String> {
    EnvValue::try_new(raw.to_owned()).map_err(|e| format!("invalid environment value `{raw}`: {e}"))
}

fn toolchain_env(raw: &str) -> Result<EnvValue, String> {
    let valid = ToolchainName::try_new(raw.to_owned())
        .map_err(|e| format!("invalid toolchain name `{raw}`: {e}"))?;
    EnvValue::try_new(valid.into_inner())
        .map_err(|e| format!("invalid RUSTUP_TOOLCHAIN env value: {e}"))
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
        &["check", "--all-targets", "--manifest-path", SubManifest::Xtask.as_str()],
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
        &["fmt", "--manifest-path", SubManifest::Xtask.as_str(), "--", "--check"],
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
            SubManifest::Xtask.as_str(),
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
pub fn test(repo_root: &Path, scope: TestScope) -> Result<(), String> {
    let cargo = Program::Tool(Tool::Cargo);
    match scope {
        TestScope::SkipUi => {
            run_status(
                &cargo,
                &["test", "--all-features", "--workspace", "--", "--skip", "compile_fail_guards"],
                &[],
                &[],
                StdinMode::Inherit,
                Some(repo_root),
            )?;
        }
        TestScope::Full => {
            run_status(
                &cargo,
                &["test", "--all-features", "--workspace"],
                &[],
                &[],
                StdinMode::Inherit,
                Some(repo_root),
            )?;
        }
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
        &["test", "--manifest-path", SubManifest::Xtask.as_str()],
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

fn parse_tracked_markdown_files(stdout: &str) -> Result<TrackedMarkdownFiles, String> {
    let mut files = Vec::new();
    for line in stdout.lines().map(str::trim).filter(|s| !s.is_empty()) {
        let rel = RepoRelPath::try_new(line.to_owned())
            .map_err(|e| format!("invalid tracked markdown path `{line}`: {e}"))?;
        files.push(rel);
    }
    TrackedMarkdownFiles::try_new(files)
        .map_err(|e| format!("expected 1..=512 distinct tracked markdown files: {e}"))
}

/// Checks markdown documentation formatting via `mado`.
pub fn docs(repo_root: &Path) -> Result<(), String> {
    let out = run_output(&Program::Tool(Tool::Git), &["ls-files", "*.md"], &[], Some(repo_root))?;
    if !out.success {
        return Err(format!("`git ls-files *.md` failed: {}", out.stderr.trim()));
    }
    let files = parse_tracked_markdown_files(&out.stdout)?;
    let mut args = Vec::with_capacity(files.as_inner().len() + 1);
    args.push("check".to_owned());
    args.extend(files.as_inner().iter().map(|p| p.as_inner().clone()));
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
    target: VerusTarget,
    args: &[&str],
    envs: &[(EnvVar, EnvValue)],
) -> Result<(), String> {
    let label = target.as_str();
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
        VerusTarget::CoreVerusOnly,
        &["verify", "--features", "verus", "--no-default-features", "--package", "verin-core"],
        &envs,
    )?;
    run_verus_checked(
        repo_root,
        VerusTarget::CoreAllFeatures,
        &["verify", "--all-features", "--package", "verin-core"],
        &envs,
    )
}

/// Runs Verus formal verification on `tests/verus_consumer`.
pub fn verus_consumer(repo_root: &Path) -> Result<(), String> {
    let envs = verus_env(repo_root)?;
    run_verus_checked(
        repo_root,
        VerusTarget::Consumer,
        &["verify", "--manifest-path", SubManifest::VerusConsumer.as_str()],
        &envs,
    )
}

/// Runs Verus formal verification on both `verin-core` and `tests/verus_consumer`.
pub fn verus(repo_root: &Path) -> Result<(), String> {
    verus_core(repo_root)?;
    verus_consumer(repo_root)
}

fn verify_zero_vstd(repo_root: &Path, consumer: PlainConsumer) -> Result<(), String> {
    let label = consumer.as_str();
    let manifest = consumer.manifest().as_str();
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
    let plain_manifest = SubManifest::PlainConsumer.as_str();
    run_status(
        &cargo,
        &["clippy", "--lib", "--manifest-path", plain_manifest, "--", "--deny", "warnings"],
        &[],
        &[],
        StdinMode::Inherit,
        Some(repo_root),
    )?;
    run_status(
        &cargo,
        &["doc", "--document-private-items", "--manifest-path", plain_manifest, "--no-deps"],
        &deny_docs,
        &[],
        StdinMode::Inherit,
        Some(repo_root),
    )?;
    run_status(
        &cargo,
        &["test", "--manifest-path", plain_manifest],
        &[],
        &[],
        StdinMode::Inherit,
        Some(repo_root),
    )?;
    verify_zero_vstd(repo_root, PlainConsumer::Plain)?;

    let no_std_manifest = SubManifest::NoStdConsumer.as_str();
    run_status(
        &cargo,
        &["clippy", "--lib", "--manifest-path", no_std_manifest, "--", "--deny", "warnings"],
        &[],
        &[],
        StdinMode::Inherit,
        Some(repo_root),
    )?;
    run_status(
        &cargo,
        &["doc", "--manifest-path", no_std_manifest, "--no-deps"],
        &deny_docs,
        &[],
        StdinMode::Inherit,
        Some(repo_root),
    )?;
    run_status(
        &cargo,
        &["test", "--manifest-path", no_std_manifest],
        &[],
        &[],
        StdinMode::Inherit,
        Some(repo_root),
    )?;
    verify_zero_vstd(repo_root, PlainConsumer::NoStd)
}

/// Verifies all three downstream consumers (`plain_consumer`, `no_std_consumer`, `verus_consumer`).
pub fn consumers(repo_root: &Path) -> Result<(), String> {
    verus(repo_root)?;
    plain_consumers(repo_root)?;
    run_status(
        &Program::Tool(Tool::Cargo),
        &["check", "--lib", "--manifest-path", SubManifest::VerusConsumer.as_str()],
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
        &["test", "--manifest-path", SubManifest::PlainConsumer.as_str()],
        &[(EnvVar::RustupToolchain, toolchain_env(MSRV_TOOLCHAIN)?)],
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
    let manifest = SubManifest::SkillDiff.as_str();
    run_status(
        &cargo,
        &["clippy", "--all-targets", "--manifest-path", manifest, "--", "--deny", "warnings"],
        &[],
        &[],
        StdinMode::Inherit,
        Some(repo_root),
    )?;
    run_status(
        &cargo,
        &["test", "--manifest-path", manifest],
        &[],
        &[],
        StdinMode::Inherit,
        Some(repo_root),
    )
}

/// Opt-in workspace mutation testing via `cargo-mutants` with RAII temp cleanup.
pub fn mutants(repo_root: &Path, extra_args: &ExtraArgs) -> Result<(), String> {
    let dir_name = TempEntryName::try_new(format!("mutants-tmp-{}", std::process::id()))
        .map_err(|e| format!("invalid mutants temp dir name: {e}"))?;
    let tmp_guard = TempDirGuard::create_under(&repo_root.join("target"), &dir_name)?;
    let mut args =
        vec!["mutants".to_owned(), "--jobs".to_owned(), "2".to_owned(), "--workspace".to_owned()];
    extra_args.extend_strings(&mut args);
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
pub fn verus_mutants(repo_root: &Path, extra_args: &ExtraArgs) -> Result<(), String> {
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
    extra_args.extend_strings(&mut args);
    run_status(&vm_bin, &args, &envs, &[], StdinMode::Inherit, Some(repo_root))
}

/// Opt-in diff-scoped per-function isolated coverage/mutation audit via RTI.
pub fn rti(repo_root: &Path, scope: RtiScope, extra_args: &ExtraArgs) -> Result<(), String> {
    let rti_bin = resolve_custom_program(EnvVar::RtiBin, "rti")?;
    let mut args = Vec::new();
    if matches!(scope, RtiScope::AllFunctions) {
        args.push("--all-functions".to_owned());
    }
    args.push("--coverage".to_owned());
    extra_args.extend_strings(&mut args);
    run_status(&rti_bin, &args, &[], &[], StdinMode::Inherit, Some(repo_root))
}

/// Opt-in coverage-guided `cargo-fuzz` differential harnesses.
pub fn fuzz(
    repo_root: &Path,
    target: FuzzTargetSelection,
    seconds: FuzzSeconds,
) -> Result<(), String> {
    let targets: Vec<FuzzTarget> = match target {
        FuzzTargetSelection::All => FuzzTarget::members().to_vec(),
        FuzzTargetSelection::Single(t) => vec![t],
    };
    let time_arg = format!("-max_total_time={}", seconds.as_inner());
    let envs = [(EnvVar::RustupToolchain, toolchain_env(FUZZ_TOOLCHAIN)?)];
    let cargo = Program::Tool(Tool::Cargo);
    for t in targets {
        run_status(
            &cargo,
            &["fuzz", "run", t.as_str(), "--", &time_arg, "-rss_limit_mb=4096"],
            &envs,
            &[],
            StdinMode::Inherit,
            Some(repo_root),
        )?;
    }
    Ok(())
}

/// Opt-in coverage-guided `cargo-fuzz` differential harness for `skills/verin-to-rust`.
pub fn skill_fuzz(repo_root: &Path, seconds: FuzzSeconds) -> Result<(), String> {
    let time_arg = format!("-max_total_time={}", seconds.as_inner());
    run_status(
        &Program::Tool(Tool::Cargo),
        &["fuzz", "run", "fuzz-verin-to-rust", "--", &time_arg, "-rss_limit_mb=4096"],
        &[(EnvVar::RustupToolchain, toolchain_env(FUZZ_TOOLCHAIN)?)],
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
    test(repo_root, TestScope::Full)?;
    examples::run(repo_root)?;
    doc_build(repo_root)?;
    docs(repo_root)?;
    llms_full::run(repo_root, llms_full::LlmsFullMode::Check)
}

/// Runs the 4-axis 100.00% coverage gate.
pub fn run_coverage(repo_root: &Path) -> Result<(), String> {
    coverage::run(repo_root)
}

#[cfg(test)]
mod tests {
    mod fuzz_target_selection {
        mod parse {
            use super::super::super::{FuzzTarget, FuzzTargetSelection};

            #[test]
            fn parses_all_and_known_targets_and_rejects_unknown_inputs() {
                assert_eq!(FuzzTargetSelection::parse("all"), Ok(FuzzTargetSelection::All));
                assert_eq!(
                    FuzzTargetSelection::parse("fuzz_schema_oracle"),
                    Ok(FuzzTargetSelection::Single(FuzzTarget::SchemaOracle))
                );
                assert!(FuzzTargetSelection::parse("--help").is_err());
            }
        }
    }

    mod fuzz_seconds {
        mod try_new {
            use super::super::super::FuzzSeconds;

            #[test]
            fn enforces_inclusive_day_bounds() {
                assert!(FuzzSeconds::try_new(0).is_err());
                assert!(FuzzSeconds::try_new(86_401).is_err());
                assert!(FuzzSeconds::try_new(15).is_ok());
            }
        }
    }

    mod parse_tracked_markdown_files {
        use super::super::parse_tracked_markdown_files;

        #[test]
        fn rejects_empty_duplicates_and_traversal() {
            let ok = parse_tracked_markdown_files("README.md\ndocs/DESIGN.md\n").unwrap();
            assert_eq!(ok.as_inner().len(), 2);
            assert!(parse_tracked_markdown_files("").is_err());
            assert!(parse_tracked_markdown_files("README.md\nREADME.md\n").is_err());
            assert!(parse_tracked_markdown_files("../escape.md\n").is_err());
        }
    }
}

#[cfg(test)]
mod proptests {
    mod fuzz_target_selection {
        mod parse {
            use proptest::prelude::*;

            use super::super::super::{FuzzTarget, FuzzTargetSelection};

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn roundtrips_all_targets_and_rejects_unknown_names(
                    idx in 0usize..FuzzTarget::members().len(),
                    bogus in "unknown_[a-z0-9]{1,12}",
                ) {
                    let target = FuzzTarget::members()[idx];
                    prop_assert_eq!(
                        FuzzTargetSelection::parse(target.as_str()),
                        Ok(FuzzTargetSelection::Single(target))
                    );
                    prop_assert!(FuzzTargetSelection::parse(&bogus).is_err());
                }
            }
        }
    }

    mod fuzz_seconds {
        mod try_new {
            use proptest::prelude::*;

            use super::super::super::FuzzSeconds;

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn accepts_in_range_and_rejects_out_of_range(secs in any::<u32>()) {
                    let expected = (1..=86_400).contains(&secs);
                    prop_assert_eq!(FuzzSeconds::try_new(secs).is_ok(), expected);
                }
            }
        }
    }

    mod parse_tracked_markdown_files {
        use std::fmt::Write as _;

        use proptest::prelude::*;

        use super::super::parse_tracked_markdown_files;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn parses_unique_markdown_paths_and_rejects_duplicates(count in 1usize..=8usize) {
                let mut stdout = String::new();
                for idx in 0..count {
                    let _ = writeln!(stdout, "docs/page_{idx}.md");
                }
                let parsed = parse_tracked_markdown_files(&stdout).unwrap();
                prop_assert_eq!(parsed.as_inner().len(), count);

                let dup = "docs/page_0.md\ndocs/page_0.md\n";
                prop_assert!(parse_tracked_markdown_files(dup).is_err());
            }
        }
    }
}
