//! Core Cargo, Verus, Kani, consumer, documentation, and opt-in assurance tasks.

use std::path::Path;

use crate::cmd::{
    CommandRunner, EnvArg, EnvVar, ExecutablePath, ExtraArgs, Program, RepoRelPath, StaticEnvValue,
    StdinMode, TempDirGuard, TempDirPrefix, Tool, verus_env,
};
use crate::{coverage, examples, llms_full, plan_check, shell_lint, verify};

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

    const fn doc_args(self) -> &'static [&'static str] {
        match self {
            Self::Plain => {
                const {
                    &[
                        "doc",
                        "--document-private-items",
                        "--manifest-path",
                        SubManifest::PlainConsumer.as_str(),
                        "--no-deps",
                    ]
                }
            }
            Self::NoStd => {
                const { &["doc", "--manifest-path", SubManifest::NoStdConsumer.as_str(), "--no-deps"] }
            }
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
    #[verin(wire = "verin (--all-features)")]
    FacadeAllFeatures,
    #[verin(wire = "verus_consumer")]
    Consumer,
}

impl VerusTarget {
    const fn args(self) -> &'static [&'static str] {
        match self {
            Self::CoreVerusOnly => &[
                "verify",
                "--features",
                "verus",
                "--no-default-features",
                "--package",
                "verin-core",
            ],
            Self::CoreAllFeatures => &["verify", "--all-features", "--package", "verin-core"],
            Self::FacadeAllFeatures => &["verify", "--all-features", "--package", "verin"],
            Self::Consumer => {
                const { &["verify", "--manifest-path", SubManifest::VerusConsumer.as_str()] }
            }
        }
    }
}

fn resolve_custom_program(
    var: EnvVar,
    default_tool: Tool,
    runner: &impl CommandRunner,
) -> Result<Program, String> {
    match runner.read_env(var)? {
        Some(v) => ExecutablePath::try_new(v.into_inner())
            .map(Program::Custom)
            .map_err(|e| format!("invalid executable override for `{}`: {e}", var.as_str())),
        None => Ok(Program::Tool(default_tool)),
    }
}

/// Fast type-check across workspace and `xtask`.
pub fn check(repo_root: &Path, runner: &mut impl CommandRunner) -> Result<(), String> {
    let cargo = Program::Tool(Tool::Cargo);
    runner.run_status(
        &cargo,
        &["check", "--all-features", "--all-targets", "--workspace"],
        &[],
        &[],
        StdinMode::Inherit,
        Some(repo_root),
    )?;
    runner.run_status(
        &cargo,
        &["check", "--all-targets", "--manifest-path", SubManifest::Xtask.as_str()],
        &[],
        &[],
        StdinMode::Inherit,
        Some(repo_root),
    )
}

/// Rustfmt check across workspace and `xtask`.
pub fn fmt_check(repo_root: &Path, runner: &mut impl CommandRunner) -> Result<(), String> {
    let cargo = Program::Tool(Tool::Cargo);
    runner.run_status(
        &cargo,
        &["fmt", "--all", "--", "--check"],
        &[],
        &[],
        StdinMode::Inherit,
        Some(repo_root),
    )?;
    runner.run_status(
        &cargo,
        &["fmt", "--manifest-path", SubManifest::Xtask.as_str(), "--", "--check"],
        &[],
        &[],
        StdinMode::Inherit,
        Some(repo_root),
    )
}

/// Clippy lint gate across workspace (`--all-features` & `--no-default-features`) and `xtask`.
pub fn lint(repo_root: &Path, runner: &mut impl CommandRunner) -> Result<(), String> {
    let cargo = Program::Tool(Tool::Cargo);
    runner.run_status(
        &cargo,
        &["clippy", "--all-features", "--all-targets", "--workspace", "--", "--deny", "warnings"],
        &[],
        &[],
        StdinMode::Inherit,
        Some(repo_root),
    )?;
    runner.run_status(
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
    runner.run_status(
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

#[verin::closed_set]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FeatureSlice {
    #[verin(wire = "no-default-features")]
    NoDefault,
    #[verin(wire = "serde")]
    Serde,
    #[verin(wire = "schemars")]
    Schemars,
    #[verin(wire = "proptest")]
    Proptest,
    #[verin(wire = "schemars,proptest")]
    SchemaAndProptest,
    #[verin(wire = "chrono,serde")]
    ChronoAndSerde,
    #[verin(wire = "decimal,serde")]
    DecimalAndSerde,
    #[verin(wire = "url,serde")]
    UrlAndSerde,
    #[verin(wire = "uuid,serde")]
    UuidAndSerde,
    #[verin(wire = "verus")]
    Verus,
    #[verin(wire = "all-features")]
    AllFeatures,
}

impl FeatureSlice {
    const fn cargo_args(self) -> &'static [&'static str] {
        match self {
            Self::NoDefault => &["check", "--workspace", "--all-targets", "--no-default-features"],
            Self::Serde => {
                &["check", "--workspace", "--tests", "--no-default-features", "--features", "serde"]
            }
            Self::Schemars => {
                &["check", "--workspace", "--no-default-features", "--features", "schemars"]
            }
            Self::Proptest => {
                &["check", "--workspace", "--no-default-features", "--features", "proptest"]
            }
            // Earlier unlocked workspace checks ensure Cargo.lock exists.
            Self::SchemaAndProptest => &[
                "check",
                "--locked",
                "-p",
                "verin",
                "--no-default-features",
                "--features",
                "schemars,proptest",
                "--test",
                "schema_and_proptest",
            ],
            Self::ChronoAndSerde => &[
                "test",
                "--locked",
                "-p",
                "verin",
                "--no-default-features",
                "--features",
                "chrono,serde",
                "--test",
                "carrier_serde_additivity",
            ],
            Self::DecimalAndSerde => &[
                "test",
                "--locked",
                "-p",
                "verin",
                "--no-default-features",
                "--features",
                "decimal,serde",
                "--test",
                "carrier_serde_additivity",
            ],
            Self::UrlAndSerde => &[
                "test",
                "--locked",
                "-p",
                "verin",
                "--no-default-features",
                "--features",
                "url,serde",
                "--test",
                "carrier_serde_additivity",
            ],
            Self::UuidAndSerde => &[
                "test",
                "--locked",
                "-p",
                "verin",
                "--no-default-features",
                "--features",
                "uuid,serde",
                "--test",
                "carrier_serde_additivity",
            ],
            Self::Verus => {
                &["check", "--workspace", "--no-default-features", "--features", "verus"]
            }
            Self::AllFeatures => &["check", "--workspace", "--all-targets", "--all-features"],
        }
    }
}

/// Check the workspace feature matrix, compile `schema_and_proptest`
/// with only its declared `schemars` and `proptest` features, test
/// carrier+`serde` feature additivity without legacy `*-serde` aliases,
/// and verify the downstream feature-transition inventory under
/// `tests/feature_matrix/`.
pub fn feature_matrix(repo_root: &Path, runner: &mut impl CommandRunner) -> Result<(), String> {
    let cargo = Program::Tool(Tool::Cargo);
    for &slice in FeatureSlice::members() {
        runner.run_status(
            &cargo,
            slice.cargo_args(),
            &[],
            &[],
            StdinMode::Inherit,
            Some(repo_root),
        )?;
    }
    crate::feature_matrix::run(repo_root, runner)
}

/// Runs unit, integration, and doc tests across all-features, no-default-features, and `xtask`.
pub fn test(
    repo_root: &Path,
    scope: TestScope,
    runner: &mut impl CommandRunner,
) -> Result<(), String> {
    let cargo = Program::Tool(Tool::Cargo);
    let (all_features_args, no_default_args): (&[&str], &[&str]) = match scope {
        TestScope::SkipUi => (
            &["test", "--all-features", "--workspace", "--", "--skip", "compile_fail_guards"],
            &[
                "test",
                "--no-default-features",
                "--workspace",
                "--",
                "--skip",
                "compile_fail_guards",
            ],
        ),
        TestScope::Full => (
            &["test", "--all-features", "--workspace"],
            &["test", "--no-default-features", "--workspace"],
        ),
    };
    runner.run_status(&cargo, all_features_args, &[], &[], StdinMode::Inherit, Some(repo_root))?;
    runner.run_status(&cargo, no_default_args, &[], &[], StdinMode::Inherit, Some(repo_root))?;
    runner.run_status(
        &cargo,
        &["test", "-p", "verin-core", "--release", "--all-features", "--lib", "boundary::url"],
        &[],
        &[],
        StdinMode::Inherit,
        Some(repo_root),
    )?;
    runner.run_status(
        &cargo,
        &["test", "--manifest-path", SubManifest::Xtask.as_str()],
        &[],
        &[],
        StdinMode::Inherit,
        Some(repo_root),
    )
}

/// Runs `trybuild` compile-fail and pass UI tests under both `--all-features`
/// and `--no-default-features`.
pub fn ui_tests(repo_root: &Path, runner: &mut impl CommandRunner) -> Result<(), String> {
    let cargo = Program::Tool(Tool::Cargo);
    runner.run_status(
        &cargo,
        &["test", "--all-features", "--test", "compile_fail"],
        &[],
        &[],
        StdinMode::Inherit,
        Some(repo_root),
    )?;
    runner.run_status(
        &cargo,
        &["test", "--no-default-features", "--test", "compile_fail"],
        &[],
        &[],
        StdinMode::Inherit,
        Some(repo_root),
    )
}

fn parse_tracked_markdown_files(stdout: &str) -> Result<TrackedMarkdownFiles, String> {
    let mut files = Vec::new();
    for line in stdout.split_terminator('\0') {
        let rel = RepoRelPath::try_new(line.to_owned())
            .map_err(|e| format!("invalid tracked markdown path `{line}`: {e}"))?;
        files.push(rel);
    }
    TrackedMarkdownFiles::try_new(files)
        .map_err(|e| format!("expected 1..=512 distinct tracked markdown files: {e}"))
}

/// Checks markdown documentation formatting via `mado`.
pub fn docs(repo_root: &Path, runner: &mut impl CommandRunner) -> Result<(), String> {
    let out = runner.run_output(
        &Program::Tool(Tool::Git),
        &["ls-files", "-z", "--", "*.md"],
        &[],
        Some(repo_root),
    )?;
    if !out.success {
        return Err(format!("`git ls-files *.md` failed: {}", out.stderr.trim()));
    }
    let files = parse_tracked_markdown_files(&out.stdout)?;
    // Prefix leading `-` names with `./` so `mado` never treats them as flags.
    let names: Vec<String> = files
        .as_inner()
        .iter()
        .map(RepoRelPath::as_inner)
        .map(|p| if p.starts_with('-') { format!("./{p}") } else { p.clone() })
        .collect();
    let mut args = Vec::with_capacity(names.len() + 1);
    args.push("check");
    args.extend(names.iter().map(String::as_str));
    runner.run_status(&Program::Tool(Tool::Mado), &args, &[], &[], StdinMode::Null, Some(repo_root))
}

/// Verifies rustdoc builds cleanly without warnings in both all-features
/// workspace mode and isolated `verin-core` no-default-features mode.
pub fn doc_build(repo_root: &Path, runner: &mut impl CommandRunner) -> Result<(), String> {
    runner.run_status(
        &Program::Tool(Tool::Cargo),
        &["doc", "--all-features", "--no-deps", "--workspace"],
        &[(EnvVar::RustdocFlags, EnvArg::Static(StaticEnvValue::RustdocDenyWarnings))],
        &[],
        StdinMode::Inherit,
        Some(repo_root),
    )?;
    runner.run_status(
        &Program::Tool(Tool::Cargo),
        &["doc", "--no-default-features", "--no-deps", "--package", "verin-core"],
        &[(EnvVar::RustdocFlags, EnvArg::Static(StaticEnvValue::RustdocDenyWarnings))],
        &[],
        StdinMode::Inherit,
        Some(repo_root),
    )
}

fn run_verus_checked(
    repo_root: &Path,
    target: VerusTarget,
    envs: &[(EnvVar, EnvArg)],
    runner: &mut impl CommandRunner,
) -> Result<(), String> {
    let label = target.as_str();
    let out = runner.run_output(
        &Program::Tool(Tool::CargoVerus),
        target.args(),
        envs,
        Some(repo_root),
    )?;
    print!("{}", out.stdout);
    eprint!("{}", out.stderr);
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

/// Runs Verus formal verification on `verin-core` (`verus`-only and
/// `--all-features`) and checks the `verin` facade crate with `--all-features`.
pub fn verus_core(repo_root: &Path, runner: &mut impl CommandRunner) -> Result<(), String> {
    let envs = verus_env(repo_root, runner)?;
    run_verus_checked(repo_root, VerusTarget::CoreVerusOnly, &envs, runner)?;
    run_verus_checked(repo_root, VerusTarget::CoreAllFeatures, &envs, runner)?;
    run_verus_checked(repo_root, VerusTarget::FacadeAllFeatures, &envs, runner)
}

fn prove_verus_consumer(repo_root: &Path, runner: &mut impl CommandRunner) -> Result<(), String> {
    let envs = verus_env(repo_root, runner)?;
    run_verus_checked(repo_root, VerusTarget::Consumer, &envs, runner)
}

fn test_verus_consumer(repo_root: &Path, runner: &mut impl CommandRunner) -> Result<(), String> {
    for subcmd in ["check", "test"] {
        runner.run_status(
            &Program::Tool(Tool::Cargo),
            &[subcmd, "--lib", "--manifest-path", SubManifest::VerusConsumer.as_str()],
            &[],
            &[],
            StdinMode::Inherit,
            Some(repo_root),
        )?;
    }
    Ok(())
}

/// Runs Verus proofs, plain-Rust `cargo check --lib`, and `cargo test --lib`
/// on `tests/verus_consumer`.
pub fn verus_consumer(repo_root: &Path, runner: &mut impl CommandRunner) -> Result<(), String> {
    prove_verus_consumer(repo_root, runner)?;
    test_verus_consumer(repo_root, runner)
}

/// Runs Verus formal verification on both `verin-core` and `tests/verus_consumer`.
pub fn verus(repo_root: &Path, runner: &mut impl CommandRunner) -> Result<(), String> {
    verus_core(repo_root, runner)?;
    prove_verus_consumer(repo_root, runner)
}

fn verify_zero_vstd(
    repo_root: &Path,
    consumer: PlainConsumer,
    runner: &mut impl CommandRunner,
) -> Result<(), String> {
    let label = consumer.as_str();
    let manifest = consumer.manifest().as_str();
    let out = runner.run_output(
        &Program::Tool(Tool::Cargo),
        &["tree", "--prefix", "none", "--manifest-path", manifest],
        &[],
        Some(repo_root),
    )?;
    if !out.success {
        return Err(format!("`cargo tree` failed for {label}: {}", out.stderr.trim()));
    }
    if out.stdout.lines().any(|line| line.split_whitespace().next() == Some("vstd")) {
        return Err(format!("ERROR: {label} pulled vstd into its dependency tree"));
    }
    Ok(())
}

/// Verifies `plain_consumer` (strict `clippy::restriction`, zero `vstd`) and
/// `no_std_consumer` (`#![no_std]` + `alloc`, zero `vstd`).
pub fn plain_consumers(repo_root: &Path, runner: &mut impl CommandRunner) -> Result<(), String> {
    let cargo = Program::Tool(Tool::Cargo);
    let deny_docs = [(EnvVar::RustdocFlags, EnvArg::Static(StaticEnvValue::RustdocDenyWarnings))];
    for &consumer in PlainConsumer::members() {
        let manifest = consumer.manifest().as_str();
        runner.run_status(
            &cargo,
            &["clippy", "--lib", "--manifest-path", manifest, "--", "--deny", "warnings"],
            &[],
            &[],
            StdinMode::Inherit,
            Some(repo_root),
        )?;
        runner.run_status(
            &cargo,
            consumer.doc_args(),
            &deny_docs,
            &[],
            StdinMode::Inherit,
            Some(repo_root),
        )?;
        runner.run_status(
            &cargo,
            &["test", "--manifest-path", manifest],
            &[],
            &[],
            StdinMode::Inherit,
            Some(repo_root),
        )?;
        verify_zero_vstd(repo_root, consumer, runner)?;
    }
    Ok(())
}

/// Verifies all three downstream consumers (`plain_consumer`, `no_std_consumer`, `verus_consumer`).
pub fn consumers(repo_root: &Path, runner: &mut impl CommandRunner) -> Result<(), String> {
    verus(repo_root, runner)?;
    plain_consumers(repo_root, runner)?;
    test_verus_consumer(repo_root, runner)?;
    println!(
        "consumers: passed plain_consumer (strict clippy::restriction) and no_std_consumer (#![no_std]) \
         with rustdoc, tests, and 0 vstd dependencies; verus_consumer passed Verus, cargo check, and cargo test"
    );
    Ok(())
}

/// Runs `cargo-deny` supply-chain check.
pub fn deny(repo_root: &Path, runner: &mut impl CommandRunner) -> Result<(), String> {
    runner.run_status(
        &Program::Tool(Tool::Cargo),
        &["deny", "check"],
        &[],
        &[],
        StdinMode::Inherit,
        Some(repo_root),
    )
}

/// Verifies MSRV (1.100.1) on standalone `plain_consumer` and `verin-macros-impl --all-features`.
pub fn msrv(repo_root: &Path, runner: &mut impl CommandRunner) -> Result<(), String> {
    let cargo = Program::Tool(Tool::Cargo);
    let msrv_env = [(EnvVar::RustupToolchain, EnvArg::Static(StaticEnvValue::MsrvToolchain))];
    runner.run_status(
        &cargo,
        &["test", "--manifest-path", SubManifest::PlainConsumer.as_str()],
        &msrv_env,
        &[],
        StdinMode::Inherit,
        Some(repo_root),
    )?;
    runner.run_status(
        &cargo,
        &["check", "--package", "verin-macros-impl", "--all-features"],
        &msrv_env,
        &[],
        StdinMode::Inherit,
        Some(repo_root),
    )
}

/// Runs Kani (CBMC) bit-precise model checking for floats, `Duration`, UUIDs, `Decimal`, and dates.
pub fn kani(repo_root: &Path, runner: &mut impl CommandRunner) -> Result<(), String> {
    runner.run_status(
        &Program::Tool(Tool::Cargo),
        &[
            "kani",
            "--features",
            "chrono,decimal,uuid",
            "--no-default-features",
            "--package",
            "verin-core",
        ],
        &[],
        &[],
        StdinMode::Inherit,
        Some(repo_root),
    )
}

/// Runs `skills/verin-to-rust` differential property tests and clippy check.
pub fn skill_diff(repo_root: &Path, runner: &mut impl CommandRunner) -> Result<(), String> {
    let cargo = Program::Tool(Tool::Cargo);
    let manifest = SubManifest::SkillDiff.as_str();
    runner.run_status(
        &cargo,
        &["clippy", "--all-targets", "--manifest-path", manifest, "--", "--deny", "warnings"],
        &[],
        &[],
        StdinMode::Inherit,
        Some(repo_root),
    )?;
    runner.run_status(
        &cargo,
        &["test", "--manifest-path", manifest],
        &[],
        &[],
        StdinMode::Inherit,
        Some(repo_root),
    )
}

/// Opt-in workspace mutation testing via `cargo-mutants` with RAII temp cleanup.
pub fn mutants(
    repo_root: &Path,
    extra_args: &ExtraArgs,
    runner: &mut impl CommandRunner,
) -> Result<(), String> {
    let tmp_guard =
        TempDirGuard::create_under_pid(&repo_root.join("target"), TempDirPrefix::MutantsTmp)?;
    let mut args =
        vec!["mutants".to_owned(), "--jobs".to_owned(), "2".to_owned(), "--workspace".to_owned()];
    extra_args.extend_strings(&mut args);
    let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let tmp_dir = EnvArg::Dir(tmp_guard.path().to_path_buf());
    runner.run_status(
        &Program::Tool(Tool::Cargo),
        &arg_refs,
        &[(EnvVar::TmpDir, tmp_dir)],
        &[EnvVar::CargoTargetDir],
        StdinMode::Inherit,
        Some(repo_root),
    )
}

/// Opt-in Verus proof-mutation testing across `verus_consumer` and `verin-core`.
pub fn verus_mutants(
    repo_root: &Path,
    extra_args: &ExtraArgs,
    runner: &mut impl CommandRunner,
) -> Result<(), String> {
    let envs = verus_env(repo_root, runner)?;
    let vm_bin = resolve_custom_program(EnvVar::VerusMutantsBin, Tool::CargoVerusMutants, runner)?;

    runner.run_status(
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
    let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
    runner.run_status(&vm_bin, &arg_refs, &envs, &[], StdinMode::Inherit, Some(repo_root))
}

/// Runs the isolated audit with scope and coverage flags first.
/// Forward caller arguments verbatim, leaving duplicate handling to RTI.
pub fn rti(
    repo_root: &Path,
    scope: RtiScope,
    extra_args: &ExtraArgs,
    runner: &mut impl CommandRunner,
) -> Result<(), String> {
    let rti_bin = resolve_custom_program(EnvVar::RtiBin, Tool::Rti, runner)?;
    let mut args = Vec::new();
    if matches!(scope, RtiScope::AllFunctions) {
        args.push("--all-functions".to_owned());
    }
    args.push("--coverage".to_owned());
    extra_args.extend_strings(&mut args);
    let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
    runner.run_status(&rti_bin, &arg_refs, &[], &[], StdinMode::Inherit, Some(repo_root))
}

/// Opt-in coverage-guided `cargo-fuzz` differential harnesses.
pub fn fuzz(
    repo_root: &Path,
    target: FuzzTargetSelection,
    seconds: FuzzSeconds,
    runner: &mut impl CommandRunner,
) -> Result<(), String> {
    let targets: Vec<FuzzTarget> = match target {
        FuzzTargetSelection::All => FuzzTarget::members().to_vec(),
        FuzzTargetSelection::Single(t) => vec![t],
    };
    let time_arg = format!("-max_total_time={}", seconds.as_inner());
    let envs = [(EnvVar::RustupToolchain, EnvArg::Static(StaticEnvValue::NightlyToolchain))];
    let cargo = Program::Tool(Tool::Cargo);
    for t in targets {
        runner.run_status(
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
pub fn skill_fuzz(
    repo_root: &Path,
    seconds: FuzzSeconds,
    runner: &mut impl CommandRunner,
) -> Result<(), String> {
    let time_arg = format!("-max_total_time={}", seconds.as_inner());
    runner.run_status(
        &Program::Tool(Tool::Cargo),
        &["fuzz", "run", "fuzz-verin-to-rust", "--", &time_arg, "-rss_limit_mb=4096"],
        &[(EnvVar::RustupToolchain, EnvArg::Static(StaticEnvValue::NightlyToolchain))],
        &[],
        StdinMode::Inherit,
        Some(&repo_root.join("skills/verin-to-rust/tests")),
    )
}

/// Full local PR verification gate.
pub fn ci(repo_root: &Path, runner: &mut impl CommandRunner) -> Result<(), String> {
    fmt_check(repo_root, runner)?;
    lint(repo_root, runner)?;
    feature_matrix(repo_root, runner)?;
    verify::run(repo_root)?;
    plan_check::run(repo_root, runner)?;
    shell_lint::run(repo_root, runner)?;
    test(repo_root, TestScope::Full, runner)?;
    examples::run(repo_root, runner)?;
    doc_build(repo_root, runner)?;
    docs(repo_root, runner)?;
    llms_full::run(repo_root, llms_full::LlmsFullMode::Check)
}

/// Runs the 4-axis 100.00% coverage gate.
pub fn run_coverage(repo_root: &Path, runner: &mut impl CommandRunner) -> Result<(), String> {
    coverage::run(repo_root, runner)
}

/// Workspace fuzz targets and their `[[bin]]` names in `fuzz/Cargo.toml`, listed
/// independently of `FuzzTarget::as_str` so a misrouted wire name fails tests.
#[cfg(test)]
const FUZZ_TARGET_BINARIES: [(FuzzTarget, &str); 4] = [
    (FuzzTarget::SerdeStreaming, "fuzz_serde_streaming"),
    (FuzzTarget::SchemaOracle, "fuzz_schema_oracle"),
    (FuzzTarget::PathAndUrl, "fuzz_path_and_url"),
    (FuzzTarget::MacrosNoPanic, "fuzz_macros_no_panic"),
];

#[cfg(test)]
fn check_markdown_names(value: &str) {
    use crate::cmd::{SystemRunner, test_support::FakeRunner};
    use std::fmt::Write as _;
    let dir = crate::cmd::test_support::create_valid_fixture_repo("names");
    let config = dir.path().join("names");
    let dashed = format!("-{value}.md");
    let names = ["plain.md", &format!(" {value}.md"), "café.md", "draft one.md", "a-b.md", &dashed];
    // `git config -z` emits NUL-terminated entries without needing a git repo.
    let run_docs = || {
        let mut runner = FakeRunner::default();
        runner.push_output(SystemRunner.run_output(
            &Program::Tool(Tool::Git),
            &["config", "-z", "--file", "names", "--get-all", "test.path"],
            &[],
            Some(dir.path()),
        ));
        (docs(dir.path(), &mut runner), runner)
    };
    let mut lines = String::from("[test]\n");
    for name in names {
        writeln!(lines, "path = \"{name}\"").unwrap();
    }
    std::fs::write(&config, lines).unwrap();
    let (result, runner) = run_docs();
    assert_eq!(result, Ok(()));
    assert_eq!(runner.output_calls[0].args, ["ls-files", "-z", "--", "*.md"]);
    assert_eq!(runner.status_calls[0].args[0], "check");
    assert_eq!(runner.status_calls[0].args[1..6], names[..5]);
    assert_eq!(runner.status_calls[0].args[6..], [format!("./{dashed}")]);
    std::fs::write(&config, b"[test]\npath = \"\xff.md\"\n").unwrap();
    let (result, runner) = run_docs();
    assert!(result.unwrap_err().contains("UTF-8"));
    assert_eq!(runner.status_calls.len(), 0);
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
                let err = FuzzTargetSelection::parse("--help").unwrap_err();
                assert!(err.contains("invalid fuzz target") && err.contains("fuzz_schema_oracle"));
            }
        }
    }

    mod check {
        use std::path::Path;

        use super::super::check;
        use crate::cmd::test_support::FakeRunner;

        #[test]
        fn runs_workspace_and_xtask_checks_and_propagates_errors() {
            let mut r = FakeRunner::default();
            check(Path::new("/repo"), &mut r).unwrap();
            assert_eq!(r.status_calls.len(), 2);
            assert_eq!(
                r.status_calls[0].args,
                vec!["check", "--all-features", "--all-targets", "--workspace"]
            );
            assert_eq!(
                r.status_calls[1].args,
                vec!["check", "--all-targets", "--manifest-path", "xtask/Cargo.toml"]
            );

            let mut fail = FakeRunner::default();
            fail.push_status(Err("err".to_owned()));
            assert_eq!(check(Path::new("/repo"), &mut fail).unwrap_err(), "err");
        }
    }

    mod fmt_check {
        use std::path::Path;

        use super::super::fmt_check;
        use crate::cmd::test_support::FakeRunner;

        #[test]
        fn runs_workspace_and_xtask_fmt_checks_and_propagates_errors() {
            let mut r = FakeRunner::default();
            fmt_check(Path::new("/repo"), &mut r).unwrap();
            assert_eq!(r.status_calls.len(), 2);
            assert_eq!(r.status_calls[0].args, vec!["fmt", "--all", "--", "--check"]);
            assert_eq!(
                r.status_calls[1].args,
                vec!["fmt", "--manifest-path", "xtask/Cargo.toml", "--", "--check"]
            );

            let mut fail = FakeRunner::default();
            fail.push_status(Err("fmt".to_owned()));
            assert_eq!(fmt_check(Path::new("/repo"), &mut fail).unwrap_err(), "fmt");
        }
    }

    mod lint {
        use std::path::Path;

        use super::super::lint;
        use crate::cmd::test_support::FakeRunner;

        #[test]
        fn runs_all_three_clippy_passes_and_propagates_errors() {
            let mut r = FakeRunner::default();
            lint(Path::new("/repo"), &mut r).unwrap();
            assert_eq!(r.status_calls.len(), 3);
            assert!(r.status_calls[0].args.contains(&"--all-features".to_owned()));
            assert!(r.status_calls[1].args.contains(&"--no-default-features".to_owned()));
            assert!(r.status_calls[2].args.contains(&"xtask/Cargo.toml".to_owned()));

            for step in 0..3 {
                let mut fail = FakeRunner::default();
                for _ in 0..step {
                    fail.push_status(Ok(()));
                }
                fail.push_status(Err("lint".to_owned()));
                assert_eq!(lint(Path::new("/repo"), &mut fail).unwrap_err(), "lint");
            }
        }
    }

    mod test {
        use std::path::Path;

        use super::super::{TestScope, test};
        use crate::cmd::test_support::FakeRunner;

        #[test]
        fn runs_full_and_skip_ui_scopes_and_propagates_errors() {
            let mut full = FakeRunner::default();
            test(Path::new("/repo"), TestScope::Full, &mut full).unwrap();
            assert_eq!(full.status_calls.len(), 4);
            assert_eq!(full.status_calls[0].args, vec!["test", "--all-features", "--workspace"]);
            assert_eq!(
                full.status_calls[1].args,
                vec!["test", "--no-default-features", "--workspace"]
            );
            assert_eq!(
                full.status_calls[2].args,
                vec![
                    "test",
                    "-p",
                    "verin-core",
                    "--release",
                    "--all-features",
                    "--lib",
                    "boundary::url",
                ]
            );
            assert_eq!(
                full.status_calls[3].args,
                vec!["test", "--manifest-path", "xtask/Cargo.toml"]
            );

            let mut skip = FakeRunner::default();
            test(Path::new("/repo"), TestScope::SkipUi, &mut skip).unwrap();
            assert_eq!(skip.status_calls.len(), 4);
            assert_eq!(
                skip.status_calls[0].args,
                vec![
                    "test",
                    "--all-features",
                    "--workspace",
                    "--",
                    "--skip",
                    "compile_fail_guards",
                ]
            );
            assert_eq!(
                skip.status_calls[1].args,
                vec![
                    "test",
                    "--no-default-features",
                    "--workspace",
                    "--",
                    "--skip",
                    "compile_fail_guards",
                ]
            );

            for (scope, step) in [
                (TestScope::Full, 0),
                (TestScope::SkipUi, 0),
                (TestScope::Full, 1),
                (TestScope::SkipUi, 1),
                (TestScope::Full, 2),
                (TestScope::Full, 3),
            ] {
                let mut fail = FakeRunner::default();
                for _ in 0..step {
                    fail.push_status(Ok(()));
                }
                fail.push_status(Err("t".to_owned()));
                assert_eq!(test(Path::new("/repo"), scope, &mut fail).unwrap_err(), "t");
            }
        }
    }

    mod ui_tests {
        use std::path::Path;

        use super::super::ui_tests;
        use crate::cmd::test_support::FakeRunner;

        #[test]
        fn invokes_compile_fail_test_target_and_propagates_errors() {
            let mut r = FakeRunner::default();
            ui_tests(Path::new("/repo"), &mut r).unwrap();
            assert_eq!(r.status_calls.len(), 2);
            assert_eq!(
                r.status_calls[0].args,
                vec!["test", "--all-features", "--test", "compile_fail"]
            );
            assert_eq!(
                r.status_calls[1].args,
                vec!["test", "--no-default-features", "--test", "compile_fail"]
            );

            let mut fail_first = FakeRunner::default();
            fail_first.push_status(Err("ui-all".to_owned()));
            assert_eq!(ui_tests(Path::new("/repo"), &mut fail_first).unwrap_err(), "ui-all");

            let mut fail_second = FakeRunner::default();
            fail_second.push_status(Ok(()));
            fail_second.push_status(Err("ui-base".to_owned()));
            assert_eq!(ui_tests(Path::new("/repo"), &mut fail_second).unwrap_err(), "ui-base");
        }
    }

    mod docs {
        use std::path::Path;

        use super::super::docs;
        use crate::cmd::test_support::FakeRunner;
        use crate::cmd::{CommandOutput, StdinMode};

        #[test]
        fn markdown_names() {
            crate::tasks::check_markdown_names("draft");
        }

        #[test]
        fn lists_markdown_files_invokes_mado_and_rejects_invalid_or_failed_git_output() {
            let mut r = FakeRunner::default();
            r.push_output(Ok(CommandOutput {
                success: true,
                stdout: "README.md\0docs/DESIGN.md\0".to_owned(),
                stderr: String::new(),
            }));
            docs(Path::new("/repo"), &mut r).unwrap();
            assert_eq!(r.output_calls[0].args, ["ls-files", "-z", "--", "*.md"]);
            assert_eq!(r.status_calls[0].program, "mado");
            assert_eq!(r.status_calls[0].args, vec!["check", "README.md", "docs/DESIGN.md"]);
            assert_eq!(r.status_calls[0].stdin, StdinMode::Null);

            // git spawn err, git non-zero exit, empty/dup/parent-segment markdown lists, mado err.
            let mut spawn_err = FakeRunner::default();
            spawn_err.push_output(Err("git".to_owned()));
            assert_eq!(docs(Path::new("/repo"), &mut spawn_err).unwrap_err(), "git");

            let mut git_fail = FakeRunner::default();
            git_fail.push_output(Ok(CommandOutput {
                success: false,
                stdout: String::new(),
                stderr: "bad".to_owned(),
            }));
            assert!(docs(Path::new("/repo"), &mut git_fail).unwrap_err().contains("git ls-files"));

            for bad_out in ["", "README.md\0README.md\0", "../escape.md\0"] {
                let mut bad = FakeRunner::default();
                bad.push_output(Ok(CommandOutput {
                    success: true,
                    stdout: bad_out.to_owned(),
                    stderr: String::new(),
                }));
                assert!(docs(Path::new("/repo"), &mut bad).is_err());
            }

            let mut mado_fail = FakeRunner::default();
            mado_fail.push_output(Ok(CommandOutput {
                success: true,
                stdout: "README.md\0".to_owned(),
                stderr: String::new(),
            }));
            mado_fail.push_status(Err("mado".to_owned()));
            assert_eq!(docs(Path::new("/repo"), &mut mado_fail).unwrap_err(), "mado");
        }
    }

    mod doc_build {
        use std::path::Path;

        use super::super::doc_build;
        use crate::cmd::EnvVar;
        use crate::cmd::test_support::FakeRunner;

        #[test]
        fn builds_workspace_docs_with_deny_warnings_and_propagates_errors() {
            let mut r = FakeRunner::default();
            doc_build(Path::new("/repo"), &mut r).unwrap();
            assert_eq!(r.status_calls.len(), 2);
            assert_eq!(
                r.status_calls[0].envs,
                vec![(EnvVar::RustdocFlags, "--deny warnings".to_owned())]
            );
            assert!(r.status_calls[1].args.contains(&"--no-default-features".to_owned()));

            let mut fail_first = FakeRunner::default();
            fail_first.push_status(Err("doc1".to_owned()));
            assert_eq!(doc_build(Path::new("/repo"), &mut fail_first).unwrap_err(), "doc1");

            let mut fail_second = FakeRunner::default();
            fail_second.push_status(Ok(()));
            fail_second.push_status(Err("doc2".to_owned()));
            assert_eq!(doc_build(Path::new("/repo"), &mut fail_second).unwrap_err(), "doc2");
        }
    }

    mod verus_core {
        use std::fs;
        use std::path::Path;

        use super::super::verus_core;
        use crate::cmd::test_support::FakeRunner;
        use crate::cmd::{CommandOutput, EnvVar, TempDirGuard, TempEntryName};

        #[test]
        fn runs_all_verus_core_targets_and_rejects_failures_and_auto_triggers() {
            let mut r = FakeRunner::default();
            r.push_output(Ok(CommandOutput {
                success: true,
                stdout: "ok\n".to_owned(),
                stderr: "w\n".to_owned(),
            }));
            r.push_output(Ok(CommandOutput {
                success: true,
                stdout: String::new(),
                stderr: String::new(),
            }));
            r.push_output(Ok(CommandOutput {
                success: true,
                stdout: String::new(),
                stderr: String::new(),
            }));
            verus_core(Path::new("/repo"), &mut r).unwrap();
            assert_eq!(r.output_calls.len(), 3);
            assert_eq!(r.output_calls[0].program, "cargo-verus");
            assert_eq!(r.output_calls[2].args, ["verify", "--all-features", "--package", "verin"]);

            // Propagates verus_env error.
            let name = TempEntryName::try_new(format!("verin_vc_{}", std::process::id())).unwrap();
            let dir = TempDirGuard::create_under(&std::env::temp_dir(), &name).unwrap();
            fs::create_dir_all(dir.path().join(".tools/verus-arm64-macos")).unwrap();
            let mut env_fail = FakeRunner::default();
            env_fail.set_env_err(EnvVar::Path, "env");
            assert_eq!(verus_core(dir.path(), &mut env_fail).unwrap_err(), "env");

            // Spawn err, non-zero exit, trigger in stdout, trigger in stderr, second/third target fail.
            let mut spawn_err = FakeRunner::default();
            spawn_err.push_output(Err("spawn".to_owned()));
            assert_eq!(verus_core(Path::new("/repo"), &mut spawn_err).unwrap_err(), "spawn");

            let mut fail = FakeRunner::default();
            fail.push_output(Ok(CommandOutput {
                success: false,
                stdout: String::new(),
                stderr: String::new(),
            }));
            assert!(
                verus_core(Path::new("/repo"), &mut fail)
                    .unwrap_err()
                    .contains("cargo-verus failed")
            );

            let mut trig_out = FakeRunner::default();
            trig_out.push_output(Ok(CommandOutput {
                success: true,
                stdout: "automatically chose triggers".to_owned(),
                stderr: String::new(),
            }));
            assert!(verus_core(Path::new("/repo"), &mut trig_out).unwrap_err().contains("trigger"));

            let mut trig_err = FakeRunner::default();
            trig_err.push_output(Ok(CommandOutput {
                success: true,
                stdout: String::new(),
                stderr: String::new(),
            }));
            trig_err.push_output(Ok(CommandOutput {
                success: true,
                stdout: String::new(),
                stderr: "automatically chose triggers".to_owned(),
            }));
            assert!(verus_core(Path::new("/repo"), &mut trig_err).unwrap_err().contains("trigger"));

            let mut facade_fail = FakeRunner::default();
            for _ in 0..2 {
                facade_fail.push_output(Ok(CommandOutput {
                    success: true,
                    stdout: String::new(),
                    stderr: String::new(),
                }));
            }
            facade_fail.push_output(Ok(CommandOutput {
                success: false,
                stdout: String::new(),
                stderr: String::new(),
            }));
            assert!(
                verus_core(Path::new("/repo"), &mut facade_fail)
                    .unwrap_err()
                    .contains("verin (--all-features)")
            );
        }
    }

    mod verus_consumer {
        use std::fs;
        use std::path::Path;

        use super::super::verus_consumer;
        use crate::cmd::test_support::FakeRunner;
        use crate::cmd::{CommandOutput, EnvVar, TempDirGuard, TempEntryName};

        #[test]
        fn verifies_verus_consumer_and_propagates_errors() {
            let mut r = FakeRunner::default();
            verus_consumer(Path::new("/repo"), &mut r).unwrap();
            assert_eq!(
                r.output_calls[0].args,
                vec!["verify", "--manifest-path", "tests/verus_consumer/Cargo.toml"]
            );
            assert_eq!(r.status_calls.len(), 2);
            assert_eq!(
                r.status_calls[0].args,
                vec!["check", "--lib", "--manifest-path", "tests/verus_consumer/Cargo.toml"]
            );
            assert_eq!(
                r.status_calls[1].args,
                vec!["test", "--lib", "--manifest-path", "tests/verus_consumer/Cargo.toml"]
            );

            for fail_step in 0..2 {
                let mut fail_cargo = FakeRunner::default();
                for _ in 0..fail_step {
                    fail_cargo.push_status(Ok(()));
                }
                fail_cargo.push_status(Err("vc-cargo".to_owned()));
                assert_eq!(
                    verus_consumer(Path::new("/repo"), &mut fail_cargo).unwrap_err(),
                    "vc-cargo"
                );
            }

            let name =
                TempEntryName::try_new(format!("verin_vcons_{}", std::process::id())).unwrap();
            let dir = TempDirGuard::create_under(&std::env::temp_dir(), &name).unwrap();
            fs::create_dir_all(dir.path().join(".tools/verus-arm64-macos")).unwrap();
            let mut env_fail = FakeRunner::default();
            env_fail.set_env_err(EnvVar::Path, "env");
            assert_eq!(verus_consumer(dir.path(), &mut env_fail).unwrap_err(), "env");

            let mut fail = FakeRunner::default();
            fail.push_output(Ok(CommandOutput {
                success: false,
                stdout: String::new(),
                stderr: String::new(),
            }));
            assert!(verus_consumer(Path::new("/repo"), &mut fail).is_err());
        }
    }

    mod verus {
        use std::path::Path;

        use super::super::verus;
        use crate::cmd::CommandOutput;
        use crate::cmd::test_support::FakeRunner;

        #[test]
        fn verifies_core_then_consumer_and_propagates_errors() {
            let mut r = FakeRunner::default();
            verus(Path::new("/repo"), &mut r).unwrap();
            assert_eq!(r.output_calls.len(), 4);

            let mut fail = FakeRunner::default();
            fail.push_output(Ok(CommandOutput {
                success: false,
                stdout: String::new(),
                stderr: String::new(),
            }));
            assert!(verus(Path::new("/repo"), &mut fail).is_err());
        }
    }

    mod plain_consumers {
        use std::path::Path;

        use super::super::plain_consumers;
        use crate::cmd::CommandOutput;
        use crate::cmd::test_support::FakeRunner;

        #[test]
        fn verifies_plain_and_no_std_consumers_and_enforces_zero_vstd() {
            let names = ["plain_consumer", "no_std_consumer"];
            let tree = |name: &str| CommandOutput {
                success: true,
                stdout: format!(
                    "{name} v0.0.0 (/tmp/vstd-checkout/tests/{name})\n\
                     verin v0.0.0 (/tmp/vstd-checkout)\n\
                     vstd-helper v1.0.0\n"
                ),
                stderr: String::new(),
            };
            let mut r = FakeRunner::default();
            for name in names {
                r.push_output(Ok(tree(name)));
            }
            plain_consumers(Path::new("/tmp/vstd-checkout"), &mut r).unwrap();
            assert_eq!(r.status_calls.len(), 6);
            assert_eq!(r.output_calls.len(), 2);
            for (call, name) in r.output_calls.iter().zip(names) {
                let manifest = format!("tests/{name}/Cargo.toml");
                assert_eq!(call.program, "cargo");
                assert_eq!(call.args, ["tree", "--prefix", "none", "--manifest-path", &manifest]);
            }

            // Propagates failures across every status call.
            for step in 0..6 {
                let mut fail = FakeRunner::default();
                for _ in 0..step {
                    fail.push_status(Ok(()));
                }
                fail.push_status(Err("pc".to_owned()));
                assert_eq!(plain_consumers(Path::new("/repo"), &mut fail).unwrap_err(), "pc");
            }

            // Rejects cargo tree spawn err, non-zero exit, and vstd leakage in either consumer.
            let mut spawn = FakeRunner::default();
            spawn.push_output(Err("tree".to_owned()));
            assert_eq!(plain_consumers(Path::new("/repo"), &mut spawn).unwrap_err(), "tree");

            let mut bad_tree = FakeRunner::default();
            bad_tree.push_output(Ok(CommandOutput {
                success: false,
                stdout: String::new(),
                stderr: "x".to_owned(),
            }));
            assert!(
                plain_consumers(Path::new("/repo"), &mut bad_tree)
                    .unwrap_err()
                    .contains("cargo tree")
            );

            for affected in names {
                let mut leak = FakeRunner::default();
                for name in names {
                    let mut out = tree(name);
                    if name == affected {
                        out.stdout.push_str("vstd v0.0.0\n");
                    }
                    leak.push_output(Ok(out));
                }
                let err = plain_consumers(Path::new("/tmp/vstd-checkout"), &mut leak).unwrap_err();
                assert_eq!(err, format!("ERROR: {affected} pulled vstd into its dependency tree"));
            }
        }
    }

    mod consumers {
        use std::path::Path;

        use super::super::consumers;
        use crate::cmd::CommandOutput;
        use crate::cmd::test_support::FakeRunner;

        #[test]
        fn runs_verus_plain_consumers_and_dual_mode_check() {
            let mut r = FakeRunner::default();
            consumers(Path::new("/repo"), &mut r).unwrap();
            assert_eq!(r.output_calls.len(), 6);
            assert_eq!(r.status_calls.len(), 8);
            assert_eq!(
                r.status_calls[6].args,
                vec!["check", "--lib", "--manifest-path", "tests/verus_consumer/Cargo.toml"]
            );
            assert_eq!(
                r.status_calls[7].args,
                vec!["test", "--lib", "--manifest-path", "tests/verus_consumer/Cargo.toml"]
            );

            let mut fail_verus = FakeRunner::default();
            fail_verus.push_output(Ok(CommandOutput {
                success: false,
                stdout: String::new(),
                stderr: String::new(),
            }));
            assert!(consumers(Path::new("/repo"), &mut fail_verus).is_err());

            let mut fail_plain = FakeRunner::default();
            fail_plain.push_status(Err("p".to_owned()));
            assert_eq!(consumers(Path::new("/repo"), &mut fail_plain).unwrap_err(), "p");

            let mut fail_dual = FakeRunner::default();
            for _ in 0..6 {
                fail_dual.push_status(Ok(()));
            }
            fail_dual.push_status(Err("dual".to_owned()));
            assert_eq!(consumers(Path::new("/repo"), &mut fail_dual).unwrap_err(), "dual");

            let mut fail_test = FakeRunner::default();
            for _ in 0..7 {
                fail_test.push_status(Ok(()));
            }
            fail_test.push_status(Err("test".to_owned()));
            assert_eq!(consumers(Path::new("/repo"), &mut fail_test).unwrap_err(), "test");
        }
    }

    mod deny {
        use std::path::Path;

        use super::super::deny;
        use crate::cmd::test_support::FakeRunner;

        #[test]
        fn runs_cargo_deny_check_and_propagates_errors() {
            let mut r = FakeRunner::default();
            deny(Path::new("/repo"), &mut r).unwrap();
            assert_eq!(r.status_calls[0].args, vec!["deny", "check"]);

            let mut fail = FakeRunner::default();
            fail.push_status(Err("d".to_owned()));
            assert_eq!(deny(Path::new("/repo"), &mut fail).unwrap_err(), "d");
        }
    }

    mod msrv {
        use std::path::Path;

        use super::super::msrv;
        use crate::cmd::EnvVar;
        use crate::cmd::test_support::FakeRunner;

        #[test]
        fn tests_plain_consumer_under_msrv_toolchain_and_propagates_errors() {
            let mut r = FakeRunner::default();
            msrv(Path::new("/repo"), &mut r).unwrap();
            assert_eq!(r.status_calls.len(), 2);
            assert_eq!(
                r.status_calls[0].envs,
                vec![(EnvVar::RustupToolchain, "1.100.1".to_owned())]
            );
            assert_eq!(
                r.status_calls[1].envs,
                vec![(EnvVar::RustupToolchain, "1.100.1".to_owned())]
            );

            let mut fail = FakeRunner::default();
            fail.push_status(Err("m".to_owned()));
            assert_eq!(msrv(Path::new("/repo"), &mut fail).unwrap_err(), "m");

            let mut fail2 = FakeRunner::default();
            fail2.push_status(Ok(()));
            fail2.push_status(Err("m2".to_owned()));
            assert_eq!(msrv(Path::new("/repo"), &mut fail2).unwrap_err(), "m2");
        }
    }

    mod feature_matrix {
        use super::super::feature_matrix;
        use crate::cmd::CommandOutput;
        use crate::cmd::test_support::{FakeRunner, create_valid_fixture_repo};

        #[test]
        fn checks_each_feature_slice_and_stops_at_the_first_error() {
            let dir = create_valid_fixture_repo("tasks_fm");
            let mut r = FakeRunner::default();
            r.push_output(Ok(CommandOutput {
                success: true,
                stdout: String::new(),
                stderr: String::new(),
            }));
            feature_matrix(dir.path(), &mut r).unwrap();
            assert_eq!(r.status_calls.len(), 11);
            assert_eq!(r.output_calls.len(), 1);
            assert!(r.status_calls[0].args.contains(&"--no-default-features".to_owned()));
            assert_eq!(
                r.status_calls[1].args,
                ["check", "--workspace", "--tests", "--no-default-features", "--features", "serde"]
            );
            assert!(r.status_calls[2].args.contains(&"schemars".to_owned()));
            assert!(r.status_calls[3].args.contains(&"proptest".to_owned()));
            assert_eq!(
                r.status_calls[4].args,
                [
                    "check",
                    "--locked",
                    "-p",
                    "verin",
                    "--no-default-features",
                    "--features",
                    "schemars,proptest",
                    "--test",
                    "schema_and_proptest",
                ]
            );
            for (idx, features) in
                [(5, "chrono,serde"), (6, "decimal,serde"), (7, "url,serde"), (8, "uuid,serde")]
            {
                assert_eq!(
                    r.status_calls[idx].args,
                    [
                        "test",
                        "--locked",
                        "-p",
                        "verin",
                        "--no-default-features",
                        "--features",
                        features,
                        "--test",
                        "carrier_serde_additivity",
                    ]
                );
            }
            assert!(r.status_calls[9].args.contains(&"verus".to_owned()));
            assert!(r.status_calls[10].args.contains(&"--all-features".to_owned()));

            for step in 0..r.status_calls.len() {
                let mut fail = FakeRunner::default();
                for _ in 0..step {
                    fail.push_status(Ok(()));
                }
                fail.push_status(Err("fm".to_owned()));
                assert_eq!(feature_matrix(dir.path(), &mut fail).unwrap_err(), "fm");
                assert_eq!(fail.status_calls, r.status_calls[..=step]);
            }
        }
    }

    mod kani {
        use std::path::Path;

        use super::super::kani;
        use crate::cmd::test_support::FakeRunner;

        #[test]
        fn runs_cargo_kani_for_verin_core_and_propagates_errors() {
            let mut r = FakeRunner::default();
            kani(Path::new("/repo"), &mut r).unwrap();
            assert_eq!(
                r.status_calls[0].args,
                vec![
                    "kani",
                    "--features",
                    "chrono,decimal,uuid",
                    "--no-default-features",
                    "--package",
                    "verin-core"
                ]
            );

            let mut fail = FakeRunner::default();
            fail.push_status(Err("k".to_owned()));
            assert_eq!(kani(Path::new("/repo"), &mut fail).unwrap_err(), "k");
        }
    }

    mod skill_diff {
        use std::path::Path;

        use super::super::skill_diff;
        use crate::cmd::test_support::FakeRunner;

        #[test]
        fn runs_skill_diff_clippy_and_tests_and_propagates_errors() {
            let mut r = FakeRunner::default();
            skill_diff(Path::new("/repo"), &mut r).unwrap();
            assert_eq!(r.status_calls.len(), 2);
            assert!(
                r.status_calls[0]
                    .args
                    .contains(&"skills/verin-to-rust/tests/Cargo.toml".to_owned())
            );

            let mut fail = FakeRunner::default();
            fail.push_status(Err("sd".to_owned()));
            assert_eq!(skill_diff(Path::new("/repo"), &mut fail).unwrap_err(), "sd");
        }
    }

    mod mutants {
        use std::fs;

        use super::super::mutants;
        use crate::cmd::test_support::FakeRunner;
        use crate::cmd::{EnvVar, ExtraArgs, TempDirGuard, TempEntryName};

        #[test]
        fn sets_tmpdir_unsets_cargo_target_dir_forwards_args_and_propagates_errors() {
            let name = TempEntryName::try_new(format!("verin_mut_{}", std::process::id())).unwrap();
            let repo = TempDirGuard::create_under(&std::env::temp_dir(), &name).unwrap();
            let extra = ExtraArgs::parse(&["--in-diff".to_owned()]).unwrap();
            let mut r = FakeRunner::default();
            mutants(repo.path(), &extra, &mut r).unwrap();
            assert_eq!(
                r.status_calls[0].args,
                vec!["mutants", "--jobs", "2", "--workspace", "--in-diff"]
            );
            assert_eq!(r.status_calls[0].unset_envs, vec![EnvVar::CargoTargetDir]);
            assert_eq!(r.status_calls[0].envs[0].0, EnvVar::TmpDir);

            // Propagates temp dir creation error when `target` is a file.
            let blocker_name =
                TempEntryName::try_new(format!("verin_mut_blk_{}", std::process::id())).unwrap();
            let blocked = TempDirGuard::create_under(&std::env::temp_dir(), &blocker_name).unwrap();
            fs::write(blocked.path().join("target"), "file").unwrap();
            assert!(mutants(blocked.path(), &extra, &mut r).is_err());

            let mut fail = FakeRunner::default();
            fail.push_status(Err("mut".to_owned()));
            assert_eq!(mutants(repo.path(), &extra, &mut fail).unwrap_err(), "mut");
        }
    }

    mod verus_mutants {
        use std::fs;
        use std::path::Path;

        use super::super::verus_mutants;
        use crate::cmd::test_support::FakeRunner;
        use crate::cmd::{EnvVar, ExtraArgs, TempDirGuard, TempEntryName};

        #[test]
        fn runs_consumer_and_core_verus_mutants_with_default_and_override_bins() {
            let extra = ExtraArgs::parse(&["--jobs".to_owned(), "2".to_owned()]).unwrap();
            let mut r = FakeRunner::default();
            verus_mutants(Path::new("/repo"), &extra, &mut r).unwrap();
            assert_eq!(r.status_calls.len(), 2);
            assert_eq!(r.status_calls[0].program, "cargo-verus-mutants");
            assert_eq!(
                r.status_calls[0].cwd.as_deref(),
                Some(Path::new("/repo/tests/verus_consumer"))
            );
            assert!(r.status_calls[1].args.contains(&"--jobs".to_owned()));

            let mut custom = FakeRunner::default();
            custom.set_env(EnvVar::VerusMutantsBin, "/opt/cvm");
            verus_mutants(Path::new("/repo"), &extra, &mut custom).unwrap();
            assert_eq!(custom.status_calls[0].program, "/opt/cvm");

            let mut too_long = FakeRunner::default();
            too_long.set_env(EnvVar::VerusMutantsBin, &"a".repeat(4097));
            assert!(verus_mutants(Path::new("/repo"), &extra, &mut too_long).is_err());

            let mut env_err = FakeRunner::default();
            env_err.set_env_err(EnvVar::VerusMutantsBin, "bin_err");
            assert_eq!(
                verus_mutants(Path::new("/repo"), &extra, &mut env_err).unwrap_err(),
                "bin_err"
            );

            let name = TempEntryName::try_new(format!("verin_vm_{}", std::process::id())).unwrap();
            let dir = TempDirGuard::create_under(&std::env::temp_dir(), &name).unwrap();
            fs::create_dir_all(dir.path().join(".tools/verus-arm64-macos")).unwrap();
            let mut path_err = FakeRunner::default();
            path_err.set_env_err(EnvVar::Path, "path_err");
            assert_eq!(verus_mutants(dir.path(), &extra, &mut path_err).unwrap_err(), "path_err");

            let mut fail1 = FakeRunner::default();
            fail1.push_status(Err("s1".to_owned()));
            assert_eq!(verus_mutants(Path::new("/repo"), &extra, &mut fail1).unwrap_err(), "s1");
        }
    }

    mod rti {
        use std::path::Path;

        use super::super::{RtiScope, rti};
        use crate::cmd::test_support::FakeRunner;
        use crate::cmd::{EnvVar, ExtraArgs};

        #[test]
        fn forwards_duplicate_flags_after_task_owned_prefix() {
            let flags = ["--all-functions".to_owned(), "--coverage".to_owned()];
            for forwarded in [&flags[..1], &flags[..]] {
                let extra = ExtraArgs::parse(forwarded).unwrap();
                for (scope, prefix) in [
                    (RtiScope::DiffScoped, &["--coverage"][..]),
                    (RtiScope::AllFunctions, &["--all-functions", "--coverage"][..]),
                ] {
                    let mut runner = FakeRunner::default();
                    rti(Path::new("/repo"), scope, &extra, &mut runner).unwrap();
                    let (owned, tail) = runner.status_calls[0].args.split_at(prefix.len());
                    assert_eq!(owned, prefix);
                    assert_eq!(tail, forwarded);
                }
            }
        }

        #[test]
        fn invokes_rti_for_diff_and_all_functions_scopes_with_override_support() {
            let extra = ExtraArgs::parse(&["--json".to_owned()]).unwrap();
            let mut diff = FakeRunner::default();
            rti(Path::new("/repo"), RtiScope::DiffScoped, &extra, &mut diff).unwrap();
            assert_eq!(diff.status_calls[0].program, "rti");
            assert_eq!(diff.status_calls[0].args, vec!["--coverage", "--json"]);

            let mut all = FakeRunner::default();
            all.set_env(EnvVar::RtiBin, "/tmp/rti");
            rti(Path::new("/repo"), RtiScope::AllFunctions, &extra, &mut all).unwrap();
            assert_eq!(all.status_calls[0].program, "/tmp/rti");
            assert_eq!(all.status_calls[0].args, vec!["--all-functions", "--coverage", "--json"]);

            let mut bad_env = FakeRunner::default();
            bad_env.set_env_err(EnvVar::RtiBin, "rti_err");
            assert_eq!(
                rti(Path::new("/repo"), RtiScope::DiffScoped, &extra, &mut bad_env).unwrap_err(),
                "rti_err"
            );
        }
    }

    mod fuzz {
        use std::path::Path;

        use super::super::{DEFAULT_FUZZ_SECONDS, FUZZ_TARGET_BINARIES, FuzzTargetSelection, fuzz};
        use crate::cmd::EnvVar;
        use crate::cmd::test_support::FakeRunner;

        fn default_args(name: &str) -> [&str; 6] {
            ["fuzz", "run", name, "--", "-max_total_time=15", "-rss_limit_mb=4096"]
        }

        #[test]
        fn runs_all_fuzz_targets_in_manifest_order() {
            let mut runner = FakeRunner::default();

            fuzz(Path::new("/repo"), FuzzTargetSelection::All, DEFAULT_FUZZ_SECONDS, &mut runner)
                .unwrap();

            // Check call count before zipping so missing or extra calls cannot hide.
            assert_eq!(runner.status_calls.len(), FUZZ_TARGET_BINARIES.len());
            assert_eq!(
                runner.status_calls[0].envs,
                vec![(EnvVar::RustupToolchain, "nightly-2026-12-09".to_owned())]
            );
            for (call, (_, name)) in runner.status_calls.iter().zip(FUZZ_TARGET_BINARIES) {
                assert_eq!(call.args, default_args(name), "target {name}");
            }
        }

        #[test]
        fn runs_only_the_selected_fuzz_target() {
            for (target, name) in FUZZ_TARGET_BINARIES {
                let mut runner = FakeRunner::default();

                fuzz(
                    Path::new("/repo"),
                    FuzzTargetSelection::Single(target),
                    DEFAULT_FUZZ_SECONDS,
                    &mut runner,
                )
                .unwrap();

                assert_eq!(runner.status_calls.len(), 1, "target {name}");
                assert_eq!(runner.status_calls[0].args, default_args(name), "target {name}");
            }
        }

        #[test]
        fn propagates_fuzz_runner_errors() {
            let mut fail = FakeRunner::default();
            fail.push_status(Err("f".to_owned()));
            assert_eq!(
                fuzz(Path::new("/repo"), FuzzTargetSelection::All, DEFAULT_FUZZ_SECONDS, &mut fail)
                    .unwrap_err(),
                "f"
            );
        }
    }

    mod skill_fuzz {
        use std::path::Path;

        use super::super::{DEFAULT_FUZZ_SECONDS, FuzzSeconds, skill_fuzz};
        use crate::cmd::test_support::FakeRunner;

        #[test]
        fn invokes_skill_fuzz_in_skill_tests_directory() {
            // Pair the default duration with a fixed non-default duration (29s).
            for (seconds, time) in [
                (DEFAULT_FUZZ_SECONDS, "-max_total_time=15"),
                (FuzzSeconds::const_new::<29>(), "-max_total_time=29"),
            ] {
                let mut r = FakeRunner::default();
                skill_fuzz(Path::new("/repo"), seconds, &mut r).unwrap();
                assert_eq!(r.status_calls.len(), 1);
                assert_eq!(
                    r.status_calls[0].cwd.as_deref(),
                    Some(Path::new("/repo/skills/verin-to-rust/tests"))
                );
                assert_eq!(
                    r.status_calls[0].args,
                    ["fuzz", "run", "fuzz-verin-to-rust", "--", time, "-rss_limit_mb=4096"]
                );
            }
        }
    }

    mod ci {
        use std::fs;
        use std::path::Path;

        use super::super::ci;
        use crate::cmd::CommandOutput;
        use crate::cmd::test_support::{FakeRunner, create_valid_fixture_repo};

        #[test]
        fn orchestrates_all_ci_stages_and_propagates_stage_errors() {
            let repo = create_valid_fixture_repo("verin_ci_unit");
            let root = repo.path();
            let mut r = FakeRunner::default();
            r.push_output(Ok(CommandOutput {
                success: true,
                stdout: String::new(),
                stderr: String::new(),
            }));
            r.push_output(Ok(CommandOutput {
                success: false,
                stdout: String::new(),
                stderr: String::new(),
            }));
            r.push_output(Ok(CommandOutput {
                success: false,
                stdout: String::new(),
                stderr: String::new(),
            }));
            r.push_output(Ok(CommandOutput {
                success: true,
                stdout: "README.md\0".to_owned(),
                stderr: String::new(),
            }));
            ci(root, &mut r).unwrap();
            assert_eq!(r.status_calls.len(), 25);

            // The fixture has one example. The last check is mado.
            let commands = [
                "fmt", "fmt", "clippy", "clippy", "clippy", "check", "check", "check", "check",
                "check", "test", "test", "test", "test", "check", "check", "test", "test", "test",
                "test", "run", "run", "doc", "doc", "check",
            ];
            for fail_status in 0..25 {
                let mut f = FakeRunner::default();
                f.push_output(Ok(CommandOutput {
                    success: true,
                    stdout: String::new(),
                    stderr: String::new(),
                }));
                f.push_output(Ok(CommandOutput {
                    success: false,
                    stdout: String::new(),
                    stderr: String::new(),
                }));
                f.push_output(Ok(CommandOutput {
                    success: false,
                    stdout: String::new(),
                    stderr: String::new(),
                }));
                f.push_output(Ok(CommandOutput {
                    success: true,
                    stdout: "README.md\0".to_owned(),
                    stderr: String::new(),
                }));
                for _ in 0..fail_status {
                    f.push_status(Ok(()));
                }
                f.push_status(Err("ci_err".to_owned()));
                assert_eq!(ci(root, &mut f).unwrap_err(), "ci_err");
                let attempted: Vec<_> =
                    f.status_calls.iter().map(|call| call.args[0].as_str()).collect();
                assert_eq!(attempted, commands[..=fail_status]);
            }
            // Also propagates verify, plan_check, shell_lint, and llms_full failures.
            let mut bad = FakeRunner::default();
            assert!(ci(Path::new("/nonexistent/verin-ci-root"), &mut bad).is_err());

            let mut sl_fail = FakeRunner::default();
            sl_fail.push_output(Ok(CommandOutput {
                success: false,
                stdout: String::new(),
                stderr: String::new(),
            }));
            sl_fail.push_output(Ok(CommandOutput {
                success: false,
                stdout: String::new(),
                stderr: String::new(),
            }));
            sl_fail.push_stdin(Err("sc".to_owned()));
            assert!(ci(root, &mut sl_fail).is_err());

            fs::write(root.join("llms-full.txt"), "stale\n").unwrap();
            let mut llms_fail = FakeRunner::default();
            llms_fail.push_output(Ok(CommandOutput {
                success: false,
                stdout: String::new(),
                stderr: String::new(),
            }));
            llms_fail.push_output(Ok(CommandOutput {
                success: false,
                stdout: String::new(),
                stderr: String::new(),
            }));
            llms_fail.push_output(Ok(CommandOutput {
                success: true,
                stdout: "README.md\0".to_owned(),
                stderr: String::new(),
            }));
            assert!(ci(root, &mut llms_fail).is_err());

            fs::write(root.join("plan.yaml"), "tasks: []\n").unwrap();
            let mut plan_fail = FakeRunner::default();
            assert!(ci(root, &mut plan_fail).is_err());
        }
    }

    mod run_coverage {
        use super::super::run_coverage;
        use crate::cmd::test_support::{FakeRunner, create_valid_fixture_repo};

        #[test]
        fn delegates_to_coverage_gate() {
            let repo = create_valid_fixture_repo("verin_run_cov");
            let mut r = FakeRunner::default();
            r.push_status(Err("cov".to_owned()));
            assert_eq!(run_coverage(repo.path(), &mut r).unwrap_err(), "cov");
        }
    }
}

#[cfg(test)]
mod proptests {
    fn path_segment() -> impl proptest::strategy::Strategy<Value = String> {
        proptest::string::string_regex("[a-z]{1,8}").expect("valid pattern")
    }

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
                    target in any::<FuzzTarget>(),
                    bogus in proptest::string::string_regex("unknown_[a-z0-9]{1,12}")
                        .expect("valid pattern"),
                ) {
                    prop_assert_eq!(FuzzTargetSelection::parse("all"), Ok(FuzzTargetSelection::All));
                    prop_assert_eq!(
                        FuzzTargetSelection::parse(target.as_str()),
                        Ok(FuzzTargetSelection::Single(target))
                    );
                    let err = FuzzTargetSelection::parse(&bogus).unwrap_err();
                    prop_assert!(err.contains("invalid fuzz target"));
                }
            }
        }
    }

    mod check {
        use std::path::PathBuf;

        use proptest::prelude::*;

        use super::super::check;
        use crate::cmd::test_support::FakeRunner;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 16,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn runs_two_cargo_checks_for_any_repo_root(seg in super::path_segment()) {
                let root = PathBuf::from(format!("/{seg}"));
                let mut r = FakeRunner::default();
                check(&root, &mut r).unwrap();
                prop_assert_eq!(r.status_calls.len(), 2);
                prop_assert_eq!(r.status_calls[0].cwd.as_deref(), Some(root.as_path()));
                prop_assert_eq!(&r.status_calls[0].args, &vec!["check", "--all-features", "--all-targets", "--workspace"]);
                prop_assert_eq!(&r.status_calls[1].args, &vec!["check", "--all-targets", "--manifest-path", "xtask/Cargo.toml"]);

                let mut fail = FakeRunner::default();
                fail.push_status(Err("e".to_owned()));
                prop_assert!(check(&root, &mut fail).is_err());
            }
        }
    }

    mod fmt_check {
        use std::path::PathBuf;

        use proptest::prelude::*;

        use super::super::fmt_check;
        use crate::cmd::test_support::FakeRunner;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 16,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn runs_two_fmt_checks_for_any_repo_root(seg in super::path_segment()) {
                let root = PathBuf::from(format!("/{seg}"));
                let mut r = FakeRunner::default();
                fmt_check(&root, &mut r).unwrap();
                prop_assert_eq!(r.status_calls.len(), 2);
                prop_assert_eq!(&r.status_calls[0].args, &vec!["fmt", "--all", "--", "--check"]);
                prop_assert_eq!(&r.status_calls[1].args, &vec!["fmt", "--manifest-path", "xtask/Cargo.toml", "--", "--check"]);

                let mut fail = FakeRunner::default();
                fail.push_status(Err("e".to_owned()));
                prop_assert!(fmt_check(&root, &mut fail).is_err());
            }
        }
    }

    mod lint {
        use std::path::PathBuf;

        use proptest::prelude::*;

        use super::super::lint;
        use crate::cmd::test_support::FakeRunner;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 16,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn runs_three_clippy_checks_and_propagates_step_failures(seg in super::path_segment()) {
                let root = PathBuf::from(format!("/{seg}"));
                let mut r = FakeRunner::default();
                lint(&root, &mut r).unwrap();
                prop_assert_eq!(r.status_calls.len(), 3);
                for step in 0..3 {
                    let mut fail = FakeRunner::default();
                    for _ in 0..step {
                        fail.push_status(Ok(()));
                    }
                    fail.push_status(Err("e".to_owned()));
                    prop_assert!(lint(&root, &mut fail).is_err());
                }
            }
        }
    }

    mod test {
        use std::path::PathBuf;

        use proptest::prelude::*;

        use super::super::{TestScope, test};
        use crate::cmd::test_support::FakeRunner;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 16,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn runs_four_test_steps_for_both_scopes(seg in super::path_segment()) {
                let root = PathBuf::from(format!("/{seg}"));
                for scope in [TestScope::Full, TestScope::SkipUi] {
                    let mut r = FakeRunner::default();
                    test(&root, scope, &mut r).unwrap();
                    prop_assert_eq!(r.status_calls.len(), 4);
                    let expected_skip = matches!(scope, TestScope::SkipUi);
                    prop_assert_eq!(
                        r.status_calls[0].args.contains(&"--skip".to_owned()),
                        expected_skip
                    );
                    prop_assert_eq!(
                        r.status_calls[1].args.contains(&"--skip".to_owned()),
                        expected_skip
                    );
                    for step in 0..4 {
                        let mut fail = FakeRunner::default();
                        for _ in 0..step {
                            fail.push_status(Ok(()));
                        }
                        fail.push_status(Err("e".to_owned()));
                        prop_assert!(test(&root, scope, &mut fail).is_err());
                    }
                }
            }
        }
    }

    mod ui_tests {
        use std::path::PathBuf;

        use proptest::prelude::*;

        use super::super::ui_tests;
        use crate::cmd::test_support::FakeRunner;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 16,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn invokes_compile_fail_for_any_root(seg in super::path_segment()) {
                let root = PathBuf::from(format!("/{seg}"));
                let mut r = FakeRunner::default();
                ui_tests(&root, &mut r).unwrap();
                prop_assert_eq!(r.status_calls.len(), 2);
                prop_assert_eq!(&r.status_calls[0].args, &vec!["test", "--all-features", "--test", "compile_fail"]);
                prop_assert_eq!(&r.status_calls[1].args, &vec!["test", "--no-default-features", "--test", "compile_fail"]);
                let mut fail = FakeRunner::default();
                fail.push_status(Err("e".to_owned()));
                prop_assert!(ui_tests(&root, &mut fail).is_err());
            }
        }
    }

    mod docs {
        use std::fmt::Write as _;
        use std::path::Path;

        use proptest::prelude::*;

        use super::super::docs;
        use crate::cmd::CommandOutput;
        use crate::cmd::test_support::FakeRunner;

        #[test]
        fn markdown_names() {
            use proptest::test_runner::{Config, TestRunner};
            let mut runner = TestRunner::new(Config {
                cases: 16,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            });
            runner
                .run(&("[a-z]{1,12}"), |value| {
                    crate::tasks::check_markdown_names(&value);
                    Ok(())
                })
                .unwrap();
        }

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 16,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn passes_unique_markdown_paths_to_mado_and_rejects_bad_outputs(count in 1usize..=6usize) {
                let mut stdout = String::new();
                for idx in 0..count {
                    let _ = write!(stdout, "docs/page_{idx}.md\0");
                }
                let mut r = FakeRunner::default();
                r.push_output(Ok(CommandOutput { success: true, stdout, stderr: String::new() }));
                docs(Path::new("/repo"), &mut r).unwrap();
                prop_assert_eq!(&r.output_calls[0].args, &["ls-files", "-z", "--", "*.md"]);
                prop_assert_eq!(r.status_calls[0].program.as_str(), "mado");
                prop_assert_eq!(r.status_calls[0].args.len(), count + 1);

                let mut err_r = FakeRunner::default();
                err_r.push_output(Err("git".to_owned()));
                prop_assert!(docs(Path::new("/repo"), &mut err_r).is_err());

                let mut fail_git = FakeRunner::default();
                fail_git.push_output(Ok(CommandOutput { success: false, stdout: String::new(), stderr: "x".to_owned() }));
                prop_assert!(docs(Path::new("/repo"), &mut fail_git).is_err());

                for bad in ["", "a.md\0a.md\0", "../a.md\0"] {
                    let mut b = FakeRunner::default();
                    b.push_output(Ok(CommandOutput { success: true, stdout: bad.to_owned(), stderr: String::new() }));
                    prop_assert!(docs(Path::new("/repo"), &mut b).is_err());
                }
            }
        }
    }

    mod doc_build {
        use std::path::PathBuf;

        use proptest::prelude::*;

        use super::super::doc_build;
        use crate::cmd::EnvVar;
        use crate::cmd::test_support::FakeRunner;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 16,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn denies_warnings_for_any_root(seg in super::path_segment()) {
                let root = PathBuf::from(format!("/{seg}"));
                let mut r = FakeRunner::default();
                doc_build(&root, &mut r).unwrap();
                prop_assert_eq!(r.status_calls.len(), 2);
                prop_assert_eq!(&r.status_calls[0].envs, &vec![(EnvVar::RustdocFlags, "--deny warnings".to_owned())]);
                prop_assert!(r.status_calls[1].args.contains(&"--no-default-features".to_owned()));
                let mut fail = FakeRunner::default();
                fail.push_status(Err("e".to_owned()));
                prop_assert!(doc_build(&root, &mut fail).is_err());
                let mut fail2 = FakeRunner::default();
                fail2.push_status(Ok(()));
                fail2.push_status(Err("e2".to_owned()));
                prop_assert!(doc_build(&root, &mut fail2).is_err());
            }
        }
    }

    mod verus_core {
        use std::fs;
        use std::path::Path;

        use proptest::prelude::*;

        use super::super::verus_core;
        use crate::cmd::test_support::FakeRunner;
        use crate::cmd::{CommandOutput, EnvVar, TempDirGuard, TempEntryName};

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 8,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn checks_all_targets_and_enforces_zero_auto_triggers(id in 0u32..100_000u32) {
                let mut r = FakeRunner::default();
                r.push_output(Ok(CommandOutput { success: true, stdout: "ok".to_owned(), stderr: "w".to_owned() }));
                r.push_output(Ok(CommandOutput { success: true, stdout: String::new(), stderr: String::new() }));
                r.push_output(Ok(CommandOutput { success: true, stdout: String::new(), stderr: String::new() }));
                verus_core(Path::new("/repo"), &mut r).unwrap();
                prop_assert_eq!(r.output_calls.len(), 3);

                let name = TempEntryName::try_new(format!("verin_pvc_{}_{id}", std::process::id())).unwrap();
                let dir = TempDirGuard::create_under(&std::env::temp_dir(), &name).unwrap();
                fs::create_dir_all(dir.path().join(".tools/verus-arm64-macos")).unwrap();
                let mut env_fail = FakeRunner::default();
                env_fail.set_env_err(EnvVar::Path, "e");
                prop_assert!(verus_core(dir.path(), &mut env_fail).is_err());

                let mut spawn = FakeRunner::default();
                spawn.push_output(Err("e".to_owned()));
                prop_assert!(verus_core(Path::new("/repo"), &mut spawn).is_err());

                let mut fail = FakeRunner::default();
                fail.push_output(Ok(CommandOutput { success: false, stdout: String::new(), stderr: String::new() }));
                prop_assert!(verus_core(Path::new("/repo"), &mut fail).is_err());

                let mut t1 = FakeRunner::default();
                t1.push_output(Ok(CommandOutput { success: true, stdout: "automatically chose triggers".to_owned(), stderr: String::new() }));
                prop_assert!(verus_core(Path::new("/repo"), &mut t1).is_err());

                let mut t2 = FakeRunner::default();
                t2.push_output(Ok(CommandOutput { success: true, stdout: String::new(), stderr: String::new() }));
                t2.push_output(Ok(CommandOutput { success: true, stdout: String::new(), stderr: "automatically chose triggers".to_owned() }));
                prop_assert!(verus_core(Path::new("/repo"), &mut t2).is_err());
            }
        }
    }

    mod verus_consumer {
        use std::fs;
        use std::path::Path;

        use proptest::prelude::*;

        use super::super::verus_consumer;
        use crate::cmd::test_support::FakeRunner;
        use crate::cmd::{CommandOutput, EnvVar, TempDirGuard, TempEntryName};

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 8,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn verifies_consumer_and_propagates_errors(id in 0u32..100_000u32) {
                let mut r = FakeRunner::default();
                verus_consumer(Path::new("/repo"), &mut r).unwrap();
                prop_assert_eq!(r.output_calls.len(), 1);
                prop_assert_eq!(r.status_calls.len(), 2);

                let mut fail_cargo = FakeRunner::default();
                fail_cargo.push_status(Err("e".to_owned()));
                prop_assert!(verus_consumer(Path::new("/repo"), &mut fail_cargo).is_err());

                let name = TempEntryName::try_new(format!("verin_pvcons_{}_{id}", std::process::id())).unwrap();
                let dir = TempDirGuard::create_under(&std::env::temp_dir(), &name).unwrap();
                fs::create_dir_all(dir.path().join(".tools/verus-arm64-macos")).unwrap();
                let mut env_fail = FakeRunner::default();
                env_fail.set_env_err(EnvVar::Path, "e");
                prop_assert!(verus_consumer(dir.path(), &mut env_fail).is_err());

                let mut fail = FakeRunner::default();
                fail.push_output(Ok(CommandOutput { success: false, stdout: String::new(), stderr: String::new() }));
                prop_assert!(verus_consumer(Path::new("/repo"), &mut fail).is_err());
            }
        }
    }

    mod verus {
        use std::path::PathBuf;

        use proptest::prelude::*;

        use super::super::verus;
        use crate::cmd::CommandOutput;
        use crate::cmd::test_support::FakeRunner;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 8,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn runs_all_four_verus_invocations(seg in super::path_segment()) {
                let root = PathBuf::from(format!("/{seg}"));
                let mut r = FakeRunner::default();
                verus(&root, &mut r).unwrap();
                prop_assert_eq!(r.output_calls.len(), 4);
                let mut fail = FakeRunner::default();
                fail.push_output(Ok(CommandOutput { success: false, stdout: String::new(), stderr: String::new() }));
                prop_assert!(verus(&root, &mut fail).is_err());
            }
        }
    }

    mod plain_consumers {
        use std::path::PathBuf;

        use proptest::prelude::*;

        use super::super::plain_consumers;
        use crate::cmd::CommandOutput;
        use crate::cmd::test_support::FakeRunner;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 8,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn checks_both_plain_consumers_and_zero_vstd(seg in super::path_segment()) {
                let root = PathBuf::from(format!("/{seg}"));
                let mut r = FakeRunner::default();
                plain_consumers(&root, &mut r).unwrap();
                prop_assert_eq!(r.status_calls.len(), 6);
                prop_assert_eq!(r.output_calls.len(), 2);

                for step in 0..6 {
                    let mut fail = FakeRunner::default();
                    for _ in 0..step {
                        fail.push_status(Ok(()));
                    }
                    fail.push_status(Err("e".to_owned()));
                    prop_assert!(plain_consumers(&root, &mut fail).is_err());
                }

                let mut spawn = FakeRunner::default();
                spawn.push_output(Err("e".to_owned()));
                prop_assert!(plain_consumers(&root, &mut spawn).is_err());

                let mut bad_tree = FakeRunner::default();
                bad_tree.push_output(Ok(CommandOutput { success: false, stdout: String::new(), stderr: "x".to_owned() }));
                prop_assert!(plain_consumers(&root, &mut bad_tree).is_err());

                let mut vstd_dir = FakeRunner::default();
                vstd_dir.push_output(Ok(CommandOutput {
                    success: true,
                    stdout: format!(
                        "plain_consumer v0.0.0 (/{seg}/vstd-checkout/tests/plain_consumer)\nverin v0.0.0 (/{seg}/vstd-checkout)\n"
                    ),
                    stderr: String::new(),
                }));
                vstd_dir.push_output(Ok(CommandOutput {
                    success: true,
                    stdout: format!(
                        "no_std_consumer v0.0.0 (/{seg}/vstd-checkout/tests/no_std_consumer)\n"
                    ),
                    stderr: String::new(),
                }));
                prop_assert!(plain_consumers(&root, &mut vstd_dir).is_ok());

                let mut vstd_leak = FakeRunner::default();
                vstd_leak.push_output(Ok(CommandOutput { success: true, stdout: "ok".to_owned(), stderr: String::new() }));
                vstd_leak.push_output(Ok(CommandOutput { success: true, stdout: "vstd".to_owned(), stderr: String::new() }));
                prop_assert!(plain_consumers(&root, &mut vstd_leak).is_err());
            }
        }
    }

    mod consumers {
        use std::path::PathBuf;

        use proptest::prelude::*;

        use super::super::consumers;
        use crate::cmd::CommandOutput;
        use crate::cmd::test_support::FakeRunner;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 8,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn runs_all_consumer_checks(seg in super::path_segment()) {
                let root = PathBuf::from(format!("/{seg}"));
                let mut r = FakeRunner::default();
                consumers(&root, &mut r).unwrap();
                prop_assert_eq!(r.status_calls.len(), 8);
                prop_assert!(r.status_calls.iter().all(|call| call.cwd.as_ref() == Some(&root)));
                prop_assert_eq!(r.output_calls.len(), 6);

                let mut fv = FakeRunner::default();
                fv.push_output(Ok(CommandOutput { success: false, stdout: String::new(), stderr: String::new() }));
                prop_assert!(consumers(&root, &mut fv).is_err());

                let mut fp = FakeRunner::default();
                fp.push_status(Err("p".to_owned()));
                prop_assert!(consumers(&root, &mut fp).is_err());

                let mut fd = FakeRunner::default();
                for _ in 0..6 {
                    fd.push_status(Ok(()));
                }
                fd.push_status(Err("d".to_owned()));
                prop_assert!(consumers(&root, &mut fd).is_err());
            }
        }
    }

    mod deny {
        use std::path::PathBuf;

        use proptest::prelude::*;

        use super::super::deny;
        use crate::cmd::test_support::FakeRunner;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 8,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn invokes_cargo_deny(seg in super::path_segment()) {
                let root = PathBuf::from(format!("/{seg}"));
                let mut r = FakeRunner::default();
                deny(&root, &mut r).unwrap();
                prop_assert_eq!(&r.status_calls[0].args, &vec!["deny", "check"]);
                let mut fail = FakeRunner::default();
                fail.push_status(Err("e".to_owned()));
                prop_assert!(deny(&root, &mut fail).is_err());
            }
        }
    }

    mod msrv {
        use std::path::PathBuf;

        use proptest::prelude::*;

        use super::super::msrv;
        use crate::cmd::EnvVar;
        use crate::cmd::test_support::FakeRunner;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 8,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn runs_msrv_toolchain(seg in super::path_segment()) {
                let root = PathBuf::from(format!("/{seg}"));
                let mut r = FakeRunner::default();
                msrv(&root, &mut r).unwrap();
                prop_assert_eq!(r.status_calls.len(), 2);
                prop_assert_eq!(&r.status_calls[0].envs, &vec![(EnvVar::RustupToolchain, "1.100.1".to_owned())]);
                let mut fail = FakeRunner::default();
                fail.push_status(Err("e".to_owned()));
                prop_assert!(msrv(&root, &mut fail).is_err());
            }
        }
    }

    mod feature_matrix {
        use proptest::prelude::*;

        use super::super::feature_matrix;
        use crate::cmd::CommandOutput;
        use crate::cmd::test_support::{FakeRunner, create_valid_fixture_repo};

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 8,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn checks_all_feature_slices(seg in super::path_segment()) {
                let dir = create_valid_fixture_repo(&format!("fm_prop_{seg}"));
                let root = dir.path();
                let mut r = FakeRunner::default();
                r.push_output(Ok(CommandOutput {
                    success: true,
                    stdout: String::new(),
                    stderr: String::new(),
                }));
                feature_matrix(root, &mut r).unwrap();
                prop_assert_eq!(r.status_calls.len(), 11);
                prop_assert_eq!(r.output_calls.len(), 1);
                for call in &r.status_calls {
                    prop_assert_eq!(call.cwd.as_deref(), Some(root));
                }
                let mut fail = FakeRunner::default();
                fail.push_status(Err("e".to_owned()));
                prop_assert!(feature_matrix(root, &mut fail).is_err());
            }
        }
    }

    mod kani {
        use std::path::PathBuf;

        use proptest::prelude::*;

        use super::super::kani;
        use crate::cmd::test_support::FakeRunner;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 8,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn runs_kani_on_verin_core(seg in super::path_segment()) {
                let root = PathBuf::from(format!("/{seg}"));
                let mut r = FakeRunner::default();
                kani(&root, &mut r).unwrap();
                prop_assert_eq!(r.status_calls[0].args[0].as_str(), "kani");
                let mut fail = FakeRunner::default();
                fail.push_status(Err("e".to_owned()));
                prop_assert!(kani(&root, &mut fail).is_err());
            }
        }
    }

    mod skill_diff {
        use std::path::PathBuf;

        use proptest::prelude::*;

        use super::super::skill_diff;
        use crate::cmd::test_support::FakeRunner;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 8,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn runs_clippy_and_tests_for_skill_diff(seg in super::path_segment()) {
                let root = PathBuf::from(format!("/{seg}"));
                let mut r = FakeRunner::default();
                skill_diff(&root, &mut r).unwrap();
                prop_assert_eq!(r.status_calls.len(), 2);
                let mut fail = FakeRunner::default();
                fail.push_status(Err("e".to_owned()));
                prop_assert!(skill_diff(&root, &mut fail).is_err());
            }
        }
    }

    mod mutants {
        use std::fs;

        use proptest::prelude::*;

        use super::super::mutants;
        use crate::cmd::test_support::FakeRunner;
        use crate::cmd::{CliArg, EnvVar, ExtraArgs, TempDirGuard, TempEntryName};

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 8,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn forwards_extra_args_and_sets_tmpdir(
                id in 0u32..100_000u32,
                arg in any::<CliArg>(),
            ) {
                let name = TempEntryName::try_new(format!("verin_pmut_{}_{id}", std::process::id())).unwrap();
                let repo = TempDirGuard::create_under(&std::env::temp_dir(), &name).unwrap();
                let extra = ExtraArgs::parse(std::slice::from_ref(arg.as_inner())).unwrap();
                let mut r = FakeRunner::default();
                mutants(repo.path(), &extra, &mut r).unwrap();
                prop_assert!(r.status_calls[0].args.contains(arg.as_inner()));
                prop_assert_eq!(&r.status_calls[0].unset_envs, &vec![EnvVar::CargoTargetDir]);

                let bname = TempEntryName::try_new(format!("verin_pmutb_{}_{id}", std::process::id())).unwrap();
                let blocked = TempDirGuard::create_under(&std::env::temp_dir(), &bname).unwrap();
                fs::write(blocked.path().join("target"), "file").unwrap();
                prop_assert!(mutants(blocked.path(), &extra, &mut r).is_err());

                let mut fail = FakeRunner::default();
                fail.push_status(Err("e".to_owned()));
                prop_assert!(mutants(repo.path(), &extra, &mut fail).is_err());
            }
        }
    }

    mod verus_mutants {
        use std::fs;
        use std::path::Path;

        use proptest::prelude::*;

        use super::super::verus_mutants;
        use crate::cmd::test_support::FakeRunner;
        use crate::cmd::{EnvVar, ExecutablePath, ExtraArgs, TempDirGuard, TempEntryName};

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 8,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn runs_both_verus_mutants_sweeps_and_handles_overrides(
                id in 0u32..100_000u32,
                bin in any::<ExecutablePath>(),
            ) {
                let extra = ExtraArgs::parse(&["--verbose".to_owned()]).unwrap();
                let mut r = FakeRunner::default();
                verus_mutants(Path::new("/repo"), &extra, &mut r).unwrap();
                prop_assert_eq!(r.status_calls.len(), 2);
                prop_assert_eq!(r.status_calls[0].program.as_str(), "cargo-verus-mutants");

                let mut custom = FakeRunner::default();
                custom.set_env(EnvVar::VerusMutantsBin, bin.as_inner());
                verus_mutants(Path::new("/repo"), &extra, &mut custom).unwrap();
                prop_assert_eq!(custom.status_calls[0].program.as_str(), bin.as_inner().as_str());

                let mut bad = FakeRunner::default();
                bad.set_env(EnvVar::VerusMutantsBin, &"a".repeat(4097));
                prop_assert!(verus_mutants(Path::new("/repo"), &extra, &mut bad).is_err());

                let mut env_err = FakeRunner::default();
                env_err.set_env_err(EnvVar::VerusMutantsBin, "e");
                prop_assert!(verus_mutants(Path::new("/repo"), &extra, &mut env_err).is_err());

                let name = TempEntryName::try_new(format!("verin_pvm_{}_{id}", std::process::id())).unwrap();
                let dir = TempDirGuard::create_under(&std::env::temp_dir(), &name).unwrap();
                fs::create_dir_all(dir.path().join(".tools/verus-arm64-macos")).unwrap();
                let mut pe = FakeRunner::default();
                pe.set_env_err(EnvVar::Path, "e");
                prop_assert!(verus_mutants(dir.path(), &extra, &mut pe).is_err());

                let mut fail1 = FakeRunner::default();
                fail1.push_status(Err("e".to_owned()));
                prop_assert!(verus_mutants(Path::new("/repo"), &extra, &mut fail1).is_err());
            }
        }
    }

    mod rti {
        use std::path::Path;

        use proptest::prelude::*;

        use super::super::{RtiScope, rti};
        use crate::cmd::test_support::FakeRunner;
        use crate::cmd::{CliArg, EnvVar, ExtraArgs};

        #[test]
        fn invokes_rti_with_scope_flag_and_extra_args() {
            use proptest::test_runner::{Config, TestRunner};

            TestRunner::new(Config {
                cases: 16,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            })
            .run(&any::<CliArg>(), |flag| {
                let flags =
                    ["--all-functions".to_owned(), flag.into_inner(), "--coverage".to_owned()];
                let diff = (RtiScope::DiffScoped, &["--coverage"][..]);
                let all = (RtiScope::AllFunctions, &["--all-functions", "--coverage"][..]);
                for (forwarded, (scope, prefix)) in [
                    (&flags[1..2], diff),
                    (&flags[1..2], all),
                    (&flags[..], diff),
                    (&flags[..], all),
                ] {
                    let extra = ExtraArgs::parse(forwarded).unwrap();
                    let mut r = FakeRunner::default();
                    rti(Path::new("/repo"), scope, &extra, &mut r).unwrap();
                    let (owned, tail) = r.status_calls[0].args.split_at(prefix.len());
                    prop_assert_eq!(owned, prefix);
                    prop_assert_eq!(tail, forwarded);

                    let mut err_r = FakeRunner::default();
                    err_r.set_env_err(EnvVar::RtiBin, "e");
                    prop_assert!(rti(Path::new("/repo"), scope, &extra, &mut err_r).is_err());
                }
                Ok(())
            })
            .unwrap();
        }
    }

    mod fuzz {
        use std::path::Path;

        use proptest::prelude::*;

        use super::super::{
            FUZZ_TARGET_BINARIES, FuzzSeconds, FuzzTarget, FuzzTargetSelection, fuzz,
        };
        use crate::cmd::test_support::FakeRunner;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 16,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn runs_expected_targets_for_any_valid_duration(
                d in any::<FuzzSeconds>(),
                target in any::<FuzzTarget>(),
            ) {
                let time = format!("-max_total_time={}", d.as_inner());
                let args = |name: &'static str| {
                    ["fuzz", "run", name, "--", &time, "-rss_limit_mb=4096"]
                };
                let mut all = FakeRunner::default();
                fuzz(Path::new("/repo"), FuzzTargetSelection::All, d, &mut all).unwrap();
                prop_assert_eq!(all.status_calls.len(), FUZZ_TARGET_BINARIES.len());
                for (call, (_, name)) in all.status_calls.iter().zip(FUZZ_TARGET_BINARIES) {
                    prop_assert_eq!(call.args.as_slice(), args(name), "target {}", name);
                }

                let (_, name) = FUZZ_TARGET_BINARIES
                    .into_iter()
                    .find(|&(t, _)| t == target)
                    .unwrap();
                let mut one = FakeRunner::default();
                fuzz(Path::new("/repo"), FuzzTargetSelection::Single(target), d, &mut one).unwrap();
                prop_assert_eq!(one.status_calls.len(), 1, "target {}", name);
                prop_assert_eq!(one.status_calls[0].args.as_slice(), args(name), "target {}", name);

                let mut fail = FakeRunner::default();
                fail.push_status(Err("e".to_owned()));
                prop_assert!(fuzz(Path::new("/repo"), FuzzTargetSelection::All, d, &mut fail).is_err());
            }
        }
    }

    mod skill_fuzz {
        use std::path::Path;

        use proptest::prelude::*;

        use super::super::{FuzzSeconds, skill_fuzz};
        use crate::cmd::test_support::FakeRunner;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 16,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn passes_exact_skill_fuzz_arguments_for_any_valid_duration(d in any::<FuzzSeconds>()) {
                let time = format!("-max_total_time={}", d.as_inner());
                let mut r = FakeRunner::default();
                skill_fuzz(Path::new("/repo"), d, &mut r).unwrap();
                prop_assert_eq!(r.status_calls.len(), 1);
                prop_assert_eq!(
                    r.status_calls[0].args.as_slice(),
                    ["fuzz", "run", "fuzz-verin-to-rust", "--", &time, "-rss_limit_mb=4096"]
                );
            }
        }
    }

    mod ci {
        use proptest::test_runner::{Config, TestRunner};

        use super::super::ci;
        use crate::cmd::CommandOutput;
        use crate::cmd::test_support::{FakeRunner, create_valid_fixture_repo};

        #[test]
        fn stops_at_the_first_failed_command() {
            let repo = create_valid_fixture_repo("verin_ci_prop");
            TestRunner::new(Config {
                cases: 4,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            })
            .run(&(0usize..25, 0u16..=u16::MAX), |(index, id)| {
                let mut runner = FakeRunner::default();
                runner.push_output(Ok(CommandOutput {
                    success: true,
                    stdout: String::new(),
                    stderr: String::new(),
                }));
                runner.push_output(Ok(CommandOutput {
                    success: false,
                    stdout: String::new(),
                    stderr: String::new(),
                }));
                runner.push_output(Ok(CommandOutput {
                    success: false,
                    stdout: String::new(),
                    stderr: String::new(),
                }));
                runner.push_output(Ok(CommandOutput {
                    success: true,
                    stdout: "README.md\0".to_owned(),
                    stderr: String::new(),
                }));
                for _ in 0..index {
                    runner.push_status(Ok(()));
                }
                let message = format!("failure {id}");
                runner.push_status(Err(message.clone()));
                runner.push_status(Err("later error".to_owned()));
                proptest::prop_assert_eq!(ci(repo.path(), &mut runner), Err(message));
                proptest::prop_assert_eq!(runner.status_calls.len(), index + 1);
                Ok(())
            })
            .unwrap();
        }
    }

    mod run_coverage {
        use proptest::prelude::*;

        use super::super::run_coverage;
        use crate::cmd::test_support::{FakeRunner, create_valid_fixture_repo};

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 8,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn delegates_and_propagates_errors(message in super::path_segment()) {
                let repo = create_valid_fixture_repo("verin_run_cov_prop");
                let mut r = FakeRunner::default();
                r.push_status(Err(message.clone()));
                prop_assert_eq!(run_coverage(repo.path(), &mut r), Err(message));
            }
        }
    }
}
