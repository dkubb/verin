//! Self-hosted `xtask` automation runner for `verin`.

mod cmd;
mod coverage;
mod examples;
mod feature_matrix;
mod llms_full;
mod plan_check;
mod shell_lint;
mod tasks;
mod verify;

use std::env;
use std::fmt::Write as _;
use std::io;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use verin::TotalMap;

use crate::cmd::{CommandRunner, ExtraArgs, SystemRunner};
use crate::llms_full::LlmsFullMode;
use crate::tasks::{DEFAULT_FUZZ_SECONDS, FuzzSeconds, FuzzTargetSelection, RtiScope, TestScope};

#[verin::closed_set]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HelpFlag {
    #[verin(wire = "-h")]
    Short,
    #[verin(wire = "--help")]
    Long,
    #[verin(wire = "help")]
    Word,
}

#[verin::closed_set]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TestFlag {
    #[verin(wire = "--skip-ui")]
    SkipUi,
}

#[verin::closed_set]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LlmsFullFlag {
    #[verin(wire = "--check")]
    Check,
}

#[verin::closed_set]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum XtaskCommand {
    #[verin(wire = "check")]
    Check,
    #[verin(wire = "fmt-check")]
    FmtCheck,
    #[verin(wire = "lint")]
    Lint,
    #[verin(wire = "feature-matrix")]
    FeatureMatrix,
    #[verin(wire = "test")]
    Test,
    #[verin(wire = "ui-tests")]
    UiTests,
    #[verin(wire = "examples")]
    Examples,
    #[verin(wire = "docs")]
    Docs,
    #[verin(wire = "doc-build")]
    DocBuild,
    #[verin(wire = "verify")]
    Verify,
    #[verin(wire = "plan-check")]
    PlanCheck,
    #[verin(wire = "shell-lint")]
    ShellLint,
    #[verin(wire = "coverage")]
    Coverage,
    #[verin(wire = "llms-full")]
    LlmsFull,
    #[verin(wire = "llms-full-check")]
    LlmsFullCheck,
    #[verin(wire = "ci")]
    Ci,
    #[verin(wire = "verus-core")]
    VerusCore,
    #[verin(wire = "verus-consumer")]
    VerusConsumer,
    #[verin(wire = "verus")]
    Verus,
    #[verin(wire = "plain-consumers")]
    PlainConsumers,
    #[verin(wire = "consumers")]
    Consumers,
    #[verin(wire = "deny")]
    Deny,
    #[verin(wire = "msrv")]
    Msrv,
    #[verin(wire = "kani")]
    Kani,
    #[verin(wire = "skill-diff")]
    SkillDiff,
    #[verin(wire = "mutants")]
    Mutants,
    #[verin(wire = "verus-mutants")]
    VerusMutants,
    #[verin(wire = "rti")]
    Rti,
    #[verin(wire = "rti-all")]
    RtiAll,
    #[verin(wire = "fuzz")]
    Fuzz,
    #[verin(wire = "skill-fuzz")]
    SkillFuzz,
}

#[verin::closed_set]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UsageSection {
    #[verin(wire = "Core verification & development:")]
    Core,
    #[verin(wire = "Formal verification & downstream consumers:")]
    Formal,
    #[verin(wire = "Opt-in deep assurance:")]
    Deep,
}

#[derive(Debug, Clone, Copy)]
struct CommandDoc {
    section: UsageSection,
    synopsis: &'static str,
    summary: &'static str,
}

impl CommandDoc {
    const fn core(synopsis: &'static str, summary: &'static str) -> Self {
        Self { section: UsageSection::Core, synopsis, summary }
    }

    const fn formal(synopsis: &'static str, summary: &'static str) -> Self {
        Self { section: UsageSection::Formal, synopsis, summary }
    }

    const fn deep(synopsis: &'static str, summary: &'static str) -> Self {
        Self { section: UsageSection::Deep, synopsis, summary }
    }
}

fn command_docs() -> TotalMap<XtaskCommand, CommandDoc> {
    use CommandDoc as D;
    use XtaskCommand as C;

    TotalMap::from_fn(|cmd| match cmd {
        C::Check => D::core("check", "Fast type-check across workspace and xtask"),
        C::FmtCheck => D::core("fmt-check", "Check rustfmt formatting across workspace and xtask"),
        C::Lint => {
            D::core("lint", "Run clippy across all-features, no-default-features, and xtask")
        }
        C::FeatureMatrix => {
            D::core("feature-matrix", "Check bounded workspace feature-combination compile matrix")
        }
        C::Test => D::core(
            "test [--skip-ui]",
            "Run unit, integration, and doc tests across workspace and xtask",
        ),
        C::UiTests => D::core("ui-tests", "Run trybuild compile-fail and pass UI suite"),
        C::Examples => D::core(
            "examples",
            "Build and run every registered example under minimal and all features",
        ),
        C::Docs => D::core("docs", "Check markdown formatting with mado"),
        C::DocBuild => D::core("doc-build", "Verify rustdoc builds cleanly without warnings"),
        C::Verify => D::core("verify", "Run AST hygiene and Verus TCB manifest verifier"),
        C::PlanCheck => {
            D::core("plan-check", "Validate plan.yaml schema, acyclicity, and task evidence")
        }
        C::ShellLint => {
            D::core("shell-lint", "Run shellcheck, shfmt, and strict-shell parity checks")
        }
        C::Coverage => D::core("coverage", "Enforce 100.00% 4-axis coverage via llvm-cov JSON"),
        C::LlmsFull => {
            D::core("llms-full [--check]", "Regenerate llms-full.txt bundle from docs and examples")
        }
        C::LlmsFullCheck => D::core("llms-full-check", "Verify llms-full.txt is up to date"),
        C::Ci => D::core("ci", "Run the full local PR verification gate"),
        C::VerusCore => D::formal("verus-core", "Run Verus formal verification on verin-core"),
        C::VerusConsumer => {
            D::formal("verus-consumer", "Verify verus_consumer with Verus and run its Rust tests")
        }
        C::Verus => {
            D::formal("verus", "Run Verus formal verification on verin-core and verus_consumer")
        }
        C::PlainConsumers => {
            D::formal("plain-consumers", "Verify plain_consumer and no_std_consumer (zero vstd)")
        }
        C::Consumers => {
            D::formal("consumers", "Verify all three downstream consumers (Verus, plain, no_std)")
        }
        C::Deny => D::formal("deny", "Run cargo-deny supply-chain license and advisory check"),
        C::Msrv => D::formal("msrv", "Verify MSRV 1.100.1 on standalone plain_consumer"),
        C::Kani => D::formal("kani", "Run Kani CBMC bit-precise proofs on verin-core"),
        C::SkillDiff => {
            D::formal("skill-diff", "Run skills/verin-to-rust differential property tests")
        }
        C::Mutants => D::deep("mutants [args]", "Run workspace cargo-mutants sweep (opt-in)"),
        C::VerusMutants => {
            D::deep("verus-mutants [args]", "Run Verus proof-mutation sweep (opt-in)")
        }
        C::Rti => {
            D::deep("rti [args]", "Run diff-scoped RTI isolated coverage/mutation audit (opt-in)")
        }
        C::RtiAll => D::deep(
            "rti-all [args]",
            "Run full-workspace RTI isolated coverage/mutation audit (opt-in)",
        ),
        C::Fuzz => D::deep(
            "fuzz [target] [seconds]",
            "Run differential cargo-fuzz targets (default: all, 15s; opt-in)",
        ),
        C::SkillFuzz => D::deep(
            "skill-fuzz [seconds]",
            "Run skills/verin-to-rust fuzz target (default: 15s; opt-in)",
        ),
    })
}

fn usage_text() -> String {
    let docs = command_docs();
    let mut out = String::from("Usage: cargo xtask <command> [args...]\n");
    for &section in UsageSection::members() {
        let _ = write!(out, "\n{}\n", section.as_str());
        for &cmd in XtaskCommand::members() {
            let doc = docs[cmd];
            if doc.section == section {
                let _ = writeln!(out, "  {:<24} {}", doc.synopsis, doc.summary);
            }
        }
    }
    out
}

fn parse_justfile_recipe_docs(src: &str) -> Result<Vec<(String, String)>, String> {
    let mut recipes = Vec::new();
    let mut pending_doc: Option<String> = None;

    for raw_line in src.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            pending_doc = None;
            continue;
        }
        if raw_line.starts_with(' ') || raw_line.starts_with('\t') {
            continue;
        }
        if let Some(comment) = raw_line.strip_prefix('#') {
            pending_doc = Some(comment.trim().to_owned());
            continue;
        }
        if raw_line.starts_with('[') {
            let names = shell_lint::attribute_names(trimmed)
                .map_err(|err| format!("justfile: `{trimmed}`: {err}"))?;
            // `just` displays the `doc` attribute instead of the preceding `#` comment.
            if names.contains(&"doc") {
                return Err(format!(
                    "justfile: forbidden `doc` attribute `{trimmed}` (describe the recipe in its `# <summary>` comment)"
                ));
            }
            continue;
        }
        if raw_line.starts_with("set ") {
            pending_doc = None;
            continue;
        }

        let Some((head, tail)) = trimmed.split_once(':') else {
            return Err(format!("justfile: malformed recipe header `{trimmed}`"));
        };
        if tail.starts_with('=') {
            return Err(format!("justfile: unsupported variable assignment `{trimmed}`"));
        }
        let Some(name) = head.split_whitespace().next() else {
            return Err(format!("justfile: empty recipe name in `{trimmed}`"));
        };
        let doc = pending_doc.take();
        if name == "default" {
            continue;
        }
        let Some(summary) = doc else {
            return Err(format!(
                "justfile: recipe `{name}` is missing a `# <summary>` doc comment"
            ));
        };
        recipes.push((name.to_owned(), summary));
    }
    Ok(recipes)
}

/// Check that the justfile declares every command recipe with its documented summary.
///
/// # Errors
///
/// Returns an error if the justfile cannot be read or parsed, or if any recipe differs.
pub fn verify_justfile_parity(root: &Path) -> Result<(), String> {
    let path = root.join("justfile");
    let src = std::fs::read_to_string(&path)
        .map_err(|err| format!("failed to read {}: {err}", path.display()))?;
    let parsed = parse_justfile_recipe_docs(&src)?;
    let docs = command_docs();
    let expected: Vec<(String, String)> = XtaskCommand::members()
        .iter()
        .map(|&cmd| (cmd.as_str().to_owned(), docs[cmd].summary.to_owned()))
        .collect();
    if parsed == expected {
        return Ok(());
    }
    let mut diffs = Vec::new();
    let len = parsed.len().max(expected.len());
    for (idx, (got, want)) in parsed
        .iter()
        .map(Some)
        .chain(std::iter::repeat(None))
        .zip(expected.iter().map(Some).chain(std::iter::repeat(None)))
        .take(len)
        .enumerate()
    {
        if got != want {
            diffs.push(format!("  index {idx}: justfile={got:?} != xtask={want:?}"));
        }
    }
    Err(format!(
        "justfile recipes/descriptions drifted from xtask `command_docs()`:\n{}",
        diffs.join("\n")
    ))
}

fn repo_root_from(manifest_dir: &Path) -> Result<PathBuf, String> {
    manifest_dir
        .parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| "failed to resolve repository root from CARGO_MANIFEST_DIR".to_owned())
}

fn ensure_no_args(cmd: XtaskCommand, rest: &[String]) -> Result<(), String> {
    if rest.is_empty() {
        Ok(())
    } else {
        Err(format!("`cargo xtask {}` does not accept extra arguments: {rest:?}", cmd.as_str()))
    }
}

fn parse_fuzz_seconds(raw: &str) -> Result<FuzzSeconds, String> {
    let parsed: u32 = raw.parse().map_err(|e| format!("invalid fuzz seconds `{raw}`: {e}"))?;
    FuzzSeconds::try_new(parsed)
        .map_err(|e| format!("fuzz seconds must be in 1..=86400 (got `{raw}`): {e}"))
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum CliRequest {
    Help,
    Check,
    FmtCheck,
    Lint,
    FeatureMatrix,
    Test(TestScope),
    UiTests,
    Examples,
    Docs,
    DocBuild,
    Verify,
    PlanCheck,
    ShellLint,
    Coverage,
    LlmsFull(LlmsFullMode),
    Ci,
    VerusCore,
    VerusConsumer,
    Verus,
    PlainConsumers,
    Consumers,
    Deny,
    Msrv,
    Kani,
    SkillDiff,
    Mutants(ExtraArgs),
    VerusMutants(ExtraArgs),
    Rti(RtiScope, ExtraArgs),
    Fuzz { target: FuzzTargetSelection, seconds: FuzzSeconds },
    SkillFuzz(FuzzSeconds),
}

enum CliError {
    UnknownCommand(String),
    InvalidArgs(String),
}

impl From<String> for CliError {
    fn from(msg: String) -> Self {
        Self::InvalidArgs(msg)
    }
}

#[allow(clippy::too_many_lines)]
fn parse_cli(args: &[String]) -> Result<CliRequest, CliError> {
    let Some((raw_cmd, rest)) = args.split_first() else {
        return Ok(CliRequest::Help);
    };
    if HelpFlag::parse(raw_cmd).is_ok() {
        return Ok(CliRequest::Help);
    }
    let cmd = XtaskCommand::parse(raw_cmd)
        .map_err(|_| CliError::UnknownCommand(format!("unknown xtask command `{raw_cmd}`")))?;

    match cmd {
        XtaskCommand::Check => {
            ensure_no_args(cmd, rest)?;
            Ok(CliRequest::Check)
        }
        XtaskCommand::FmtCheck => {
            ensure_no_args(cmd, rest)?;
            Ok(CliRequest::FmtCheck)
        }
        XtaskCommand::Lint => {
            ensure_no_args(cmd, rest)?;
            Ok(CliRequest::Lint)
        }
        XtaskCommand::FeatureMatrix => {
            ensure_no_args(cmd, rest)?;
            Ok(CliRequest::FeatureMatrix)
        }
        XtaskCommand::Test => match rest {
            [] => Ok(CliRequest::Test(TestScope::Full)),
            [flag] if TestFlag::parse(flag) == Ok(TestFlag::SkipUi) => {
                Ok(CliRequest::Test(TestScope::SkipUi))
            }
            _ => Err(CliError::InvalidArgs(format!(
                "`cargo xtask test` only accepts optional `--skip-ui`, got {rest:?}"
            ))),
        },
        XtaskCommand::UiTests => {
            ensure_no_args(cmd, rest)?;
            Ok(CliRequest::UiTests)
        }
        XtaskCommand::Examples => {
            ensure_no_args(cmd, rest)?;
            Ok(CliRequest::Examples)
        }
        XtaskCommand::Docs => {
            ensure_no_args(cmd, rest)?;
            Ok(CliRequest::Docs)
        }
        XtaskCommand::DocBuild => {
            ensure_no_args(cmd, rest)?;
            Ok(CliRequest::DocBuild)
        }
        XtaskCommand::Verify => {
            ensure_no_args(cmd, rest)?;
            Ok(CliRequest::Verify)
        }
        XtaskCommand::PlanCheck => {
            ensure_no_args(cmd, rest)?;
            Ok(CliRequest::PlanCheck)
        }
        XtaskCommand::ShellLint => {
            ensure_no_args(cmd, rest)?;
            Ok(CliRequest::ShellLint)
        }
        XtaskCommand::Coverage => {
            ensure_no_args(cmd, rest)?;
            Ok(CliRequest::Coverage)
        }
        XtaskCommand::LlmsFull => match rest {
            [] => Ok(CliRequest::LlmsFull(LlmsFullMode::Write)),
            [flag] if LlmsFullFlag::parse(flag) == Ok(LlmsFullFlag::Check) => {
                Ok(CliRequest::LlmsFull(LlmsFullMode::Check))
            }
            _ => Err(CliError::InvalidArgs(format!(
                "`cargo xtask llms-full` only accepts optional `--check`, got {rest:?}"
            ))),
        },
        XtaskCommand::LlmsFullCheck => {
            ensure_no_args(cmd, rest)?;
            Ok(CliRequest::LlmsFull(LlmsFullMode::Check))
        }
        XtaskCommand::Ci => {
            ensure_no_args(cmd, rest)?;
            Ok(CliRequest::Ci)
        }
        XtaskCommand::VerusCore => {
            ensure_no_args(cmd, rest)?;
            Ok(CliRequest::VerusCore)
        }
        XtaskCommand::VerusConsumer => {
            ensure_no_args(cmd, rest)?;
            Ok(CliRequest::VerusConsumer)
        }
        XtaskCommand::Verus => {
            ensure_no_args(cmd, rest)?;
            Ok(CliRequest::Verus)
        }
        XtaskCommand::PlainConsumers => {
            ensure_no_args(cmd, rest)?;
            Ok(CliRequest::PlainConsumers)
        }
        XtaskCommand::Consumers => {
            ensure_no_args(cmd, rest)?;
            Ok(CliRequest::Consumers)
        }
        XtaskCommand::Deny => {
            ensure_no_args(cmd, rest)?;
            Ok(CliRequest::Deny)
        }
        XtaskCommand::Msrv => {
            ensure_no_args(cmd, rest)?;
            Ok(CliRequest::Msrv)
        }
        XtaskCommand::Kani => {
            ensure_no_args(cmd, rest)?;
            Ok(CliRequest::Kani)
        }
        XtaskCommand::SkillDiff => {
            ensure_no_args(cmd, rest)?;
            Ok(CliRequest::SkillDiff)
        }
        XtaskCommand::Mutants => Ok(CliRequest::Mutants(ExtraArgs::parse(rest)?)),
        XtaskCommand::VerusMutants => Ok(CliRequest::VerusMutants(ExtraArgs::parse(rest)?)),
        XtaskCommand::Rti => Ok(CliRequest::Rti(RtiScope::DiffScoped, ExtraArgs::parse(rest)?)),
        XtaskCommand::RtiAll => {
            Ok(CliRequest::Rti(RtiScope::AllFunctions, ExtraArgs::parse(rest)?))
        }
        XtaskCommand::Fuzz => match rest {
            [] => Ok(CliRequest::Fuzz {
                target: FuzzTargetSelection::All,
                seconds: DEFAULT_FUZZ_SECONDS,
            }),
            [target] => Ok(CliRequest::Fuzz {
                target: FuzzTargetSelection::parse(target)?,
                seconds: DEFAULT_FUZZ_SECONDS,
            }),
            [target, seconds] => Ok(CliRequest::Fuzz {
                target: FuzzTargetSelection::parse(target)?,
                seconds: parse_fuzz_seconds(seconds)?,
            }),
            _ => Err(CliError::InvalidArgs(format!(
                "`cargo xtask fuzz` accepts at most `[target] [seconds]`, got {rest:?}"
            ))),
        },
        XtaskCommand::SkillFuzz => match rest {
            [] => Ok(CliRequest::SkillFuzz(DEFAULT_FUZZ_SECONDS)),
            [seconds] => Ok(CliRequest::SkillFuzz(parse_fuzz_seconds(seconds)?)),
            _ => Err(CliError::InvalidArgs(format!(
                "`cargo xtask skill-fuzz` accepts at most `[seconds]`, got {rest:?}"
            ))),
        },
    }
}

fn dispatch(
    root: &Path,
    args: &[String],
    runner: &mut impl CommandRunner,
    out: &mut impl io::Write,
) -> Result<(), String> {
    let req = match parse_cli(args) {
        Ok(req) => req,
        Err(CliError::UnknownCommand(err)) => {
            drop(write!(out, "{}", usage_text()));
            return Err(err);
        }
        Err(CliError::InvalidArgs(err)) => return Err(err),
    };

    match req {
        CliRequest::Help => write!(out, "{}", usage_text())
            .and_then(|()| out.flush())
            .map_err(|e| format!("failed to write usage text: {e}")),
        CliRequest::Check => tasks::check(root, runner),
        CliRequest::FmtCheck => tasks::fmt_check(root, runner),
        CliRequest::Lint => tasks::lint(root, runner),
        CliRequest::FeatureMatrix => tasks::feature_matrix(root, runner),
        CliRequest::Test(scope) => tasks::test(root, scope, runner),
        CliRequest::UiTests => tasks::ui_tests(root, runner),
        CliRequest::Examples => examples::run(root, runner),
        CliRequest::Docs => tasks::docs(root, runner),
        CliRequest::DocBuild => tasks::doc_build(root, runner),
        CliRequest::Verify => verify::run(root),
        CliRequest::PlanCheck => plan_check::run(root, runner),
        CliRequest::ShellLint => shell_lint::run(root, runner),
        CliRequest::Coverage => tasks::run_coverage(root, runner),
        CliRequest::LlmsFull(mode) => llms_full::run(root, mode),
        CliRequest::Ci => tasks::ci(root, runner),
        CliRequest::VerusCore => tasks::verus_core(root, runner),
        CliRequest::VerusConsumer => tasks::verus_consumer(root, runner),
        CliRequest::Verus => tasks::verus(root, runner),
        CliRequest::PlainConsumers => tasks::plain_consumers(root, runner),
        CliRequest::Consumers => tasks::consumers(root, runner),
        CliRequest::Deny => tasks::deny(root, runner),
        CliRequest::Msrv => tasks::msrv(root, runner),
        CliRequest::Kani => tasks::kani(root, runner),
        CliRequest::SkillDiff => tasks::skill_diff(root, runner),
        CliRequest::Mutants(extra) => tasks::mutants(root, &extra, runner),
        CliRequest::VerusMutants(extra) => tasks::verus_mutants(root, &extra, runner),
        CliRequest::Rti(scope, extra) => tasks::rti(root, scope, &extra, runner),
        CliRequest::Fuzz { target, seconds } => tasks::fuzz(root, target, seconds, runner),
        CliRequest::SkillFuzz(seconds) => tasks::skill_fuzz(root, seconds, runner),
    }
}

/// Run the CLI command described by `args`, writing output and diagnostics to `out` and `err_out`.
pub fn run_main(
    manifest_dir: &Path,
    args: &[String],
    runner: &mut impl CommandRunner,
    out: &mut impl io::Write,
    err_out: &mut impl io::Write,
) -> ExitCode {
    let root = match repo_root_from(manifest_dir) {
        Ok(path) => path,
        Err(err) => {
            drop(writeln!(err_out, "xtask error: {err}"));
            return ExitCode::FAILURE;
        }
    };
    match dispatch(&root, args, runner, out) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            drop(writeln!(err_out, "xtask error: {err}"));
            ExitCode::FAILURE
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    run_main(
        Path::new(env!("CARGO_MANIFEST_DIR")),
        &args,
        &mut SystemRunner,
        &mut io::stdout(),
        &mut io::stderr(),
    )
}

#[cfg(test)]
pub(crate) fn valid_justfile_text() -> String {
    let docs = command_docs();
    let mut out = String::from(
        "set shell := [\"bash\", \"--noprofile\", \"--norc\", \"-o\", \"errexit\", \"-o\", \"errtrace\", \"-o\", \"nounset\", \"-o\", \"pipefail\", \"-c\"]\n\n[private]\ndefault:\n\tjust --list\n\n",
    );
    for &cmd in XtaskCommand::members() {
        let name = cmd.as_str();
        let summary = docs[cmd].summary;
        let _ = writeln!(out, "# {summary}\n{name}:\n    cargo xtask {name}\n");
    }
    out
}

#[cfg(test)]
mod tests {
    mod verify_justfile_parity {
        use std::fs;
        use std::path::Path;

        use super::super::{valid_justfile_text, verify_justfile_parity};
        use crate::cmd::test_support::create_valid_fixture_repo;

        #[test]
        fn accepts_matching_justfile_and_rejects_missing_malformed_and_drifted_files() {
            let repo = create_valid_fixture_repo("verin_jfp_unit");
            verify_justfile_parity(repo.path()).unwrap();

            assert!(
                verify_justfile_parity(Path::new("/nonexistent/verin-justfile"))
                    .unwrap_err()
                    .contains("failed to read")
            );

            // Malformed line without colon.
            fs::write(repo.path().join("justfile"), "no_colon_here\n").unwrap();
            assert!(
                verify_justfile_parity(repo.path())
                    .unwrap_err()
                    .contains("malformed recipe header")
            );

            // Empty recipe name before colon.
            fs::write(repo.path().join("justfile"), ": body\n").unwrap();
            assert!(verify_justfile_parity(repo.path()).unwrap_err().contains("empty recipe name"));

            // Missing `# <summary>` doc comment (also covers `set ` clearing pending doc).
            fs::write(
                repo.path().join("justfile"),
                "# stale\nset shell := [\"bash\", \"-c\"]\ncheck:\n    cargo xtask check\n",
            )
            .unwrap();
            assert!(
                verify_justfile_parity(repo.path())
                    .unwrap_err()
                    .contains("missing a `# <summary>` doc comment")
            );

            // Reject `doc` attributes (which override `# <summary>`) and unreadable headers.
            for (attr, needle) in [
                ("[doc(\"Wrong summary\")]", "forbidden `doc` attribute"),
                ("[private, doc: 'Wrong summary']", "forbidden `doc` attribute"),
                ("[group('''a'b'''), doc('Wrong'), group('''c'd''')]", "triple quotes"),
                ("[doc(\"Wrong\")] # CI", "forbidden `doc` attribute"),
                ("[doc]", "forbidden `doc` attribute"),
                ("[group('a]", "unbalanced quote or bracket"),
            ] {
                let source =
                    valid_justfile_text().replacen("check:\n", &format!("{attr}\ncheck:\n"), 1);
                fs::write(repo.path().join("justfile"), source).unwrap();
                assert!(verify_justfile_parity(repo.path()).unwrap_err().contains(needle));
            }
            let grouped = valid_justfile_text().replacen(
                "check:\n",
                "[group('doc, doc')] # doc\ncheck:\n",
                1,
            );
            fs::write(repo.path().join("justfile"), grouped).unwrap();
            verify_justfile_parity(repo.path()).unwrap();

            // Reject variable or alias assignments (`:=`) impersonating a recipe.
            let assigned = valid_justfile_text().replacen(
                "check:\n    cargo xtask check\n",
                "check := \"gone\"\n",
                1,
            );
            fs::write(repo.path().join("justfile"), assigned).unwrap();
            assert!(
                verify_justfile_parity(repo.path())
                    .unwrap_err()
                    .contains("unsupported variable assignment")
            );

            // Drifted summary at index 1 while index 0 matches.
            let drifted = valid_justfile_text().replacen(
                "Check rustfmt formatting across workspace and xtask",
                "Wrong summary",
                1,
            );
            fs::write(repo.path().join("justfile"), drifted).unwrap();
            let diff_err = verify_justfile_parity(repo.path()).unwrap_err();
            assert!(diff_err.contains("index 1:") && !diff_err.contains("index 0:"));
        }
    }

    mod run_main {
        use std::io;
        use std::path::Path;
        use std::process::ExitCode;

        use super::super::{XtaskCommand, command_docs, run_main, usage_text};
        use crate::cmd::CommandOutput;
        use crate::cmd::test_support::{FakeRunner, create_valid_fixture_repo};

        fn args(items: &[&str]) -> Vec<String> {
            items.iter().map(|s| (*s).to_owned()).collect()
        }

        fn call(
            manifest_dir: &Path,
            cli: &[&str],
            runner: &mut FakeRunner,
        ) -> (ExitCode, String, String) {
            let mut out = Vec::new();
            let mut err = Vec::new();
            let code = run_main(manifest_dir, &args(cli), runner, &mut out, &mut err);
            (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
        }

        #[test]
        fn handles_help_errors_and_invalid_manifest_dir() {
            let repo = create_valid_fixture_repo("verin_rm_help");
            let manifest_dir = repo.path().join("xtask");

            // Invalid manifest_dir with no parent.
            let mut r = FakeRunner::default();
            let (code, out, err) = call(Path::new("/"), &["check"], &mut r);
            assert_eq!(code, ExitCode::FAILURE);
            assert_eq!(out, "");
            assert!(err.contains("failed to resolve repository root"));

            // Empty args and all help flags print complete usage text.
            for cli in [&[][..], &["-h"], &["--help"], &["help"]] {
                let mut hr = FakeRunner::default();
                let (c, o, e) = call(&manifest_dir, cli, &mut hr);
                assert_eq!(c, ExitCode::SUCCESS);
                assert_eq!(e, "");
                for heading in [
                    "Core verification & development:",
                    "Formal verification & downstream consumers:",
                    "Opt-in deep assurance:",
                ] {
                    assert!(o.contains(heading));
                }
                let docs = command_docs();
                let indented_lines = o.lines().filter(|l| l.starts_with("  ")).count();
                assert_eq!(indented_lines, XtaskCommand::members().len());
                for &cmd in XtaskCommand::members() {
                    assert!(o.contains(docs[cmd].synopsis));
                    assert!(o.contains(docs[cmd].summary));
                }
            }

            // Unknown command prints usage AND stderr error.
            let mut ur = FakeRunner::default();
            let (c, o, e) = call(&manifest_dir, &["not-a-cmd"], &mut ur);
            assert_eq!(c, ExitCode::FAILURE);
            assert!(o.contains("Usage: cargo xtask"));
            assert!(e.contains("unknown xtask command `not-a-cmd`"));

            // Extra args on no-arg commands fail WITHOUT printing usage.
            let no_arg_cmds = [
                "check",
                "fmt-check",
                "lint",
                "feature-matrix",
                "ui-tests",
                "examples",
                "docs",
                "doc-build",
                "verify",
                "plan-check",
                "shell-lint",
                "coverage",
                "llms-full-check",
                "ci",
                "verus-core",
                "verus-consumer",
                "verus",
                "plain-consumers",
                "consumers",
                "deny",
                "msrv",
                "kani",
                "skill-diff",
            ];
            for cmd in no_arg_cmds {
                let mut er = FakeRunner::default();
                let (c, o, e) = call(&manifest_dir, &[cmd, "extra"], &mut er);
                assert_eq!(c, ExitCode::FAILURE);
                assert_eq!(o, "");
                assert!(e.contains("does not accept extra arguments"));
            }

            // Invalid flags/args on parameterized commands.
            for bad in [
                &["test", "--bogus"][..],
                &["test", "--skip-ui", "extra"],
                &["llms-full", "--bogus"],
                &["llms-full", "--check", "extra"],
                &["mutants", ""],
                &["verus-mutants", ""],
                &["rti", ""],
                &["rti-all", ""],
                &["fuzz", "bad_target"],
                &["fuzz", "bad_target", "10"],
                &["fuzz", "all", "0"],
                &["fuzz", "all", "86401"],
                &["fuzz", "all", "abc"],
                &["fuzz", "all", "10", "extra"],
                &["skill-fuzz", "0"],
                &["skill-fuzz", "abc"],
                &["skill-fuzz", "10", "extra"],
            ] {
                let mut br = FakeRunner::default();
                let (c, o, e) = call(&manifest_dir, bad, &mut br);
                assert_eq!(c, ExitCode::FAILURE);
                assert_eq!(o, "");
                assert!(e.contains("xtask error:"));
            }
        }

        #[test]
        fn dispatches_every_xtask_command_to_its_exact_handler() {
            let repo = create_valid_fixture_repo("verin_rm_disp");
            let manifest_dir = repo.path().join("xtask");

            // Simple status-based commands: verify exit code and exact program/args signature.
            let cases: &[(&[&str], &str, usize)] = &[
                (&["check"], "check", 2),
                (&["fmt-check"], "fmt", 2),
                (&["lint"], "clippy", 3),
                (&["feature-matrix"], "schema_and_proptest", 11),
                (&["test"], "test", 4),
                (&["test", "--skip-ui"], "--skip", 4),
                (&["ui-tests"], "compile_fail", 2),
                (&["examples"], "--example", 2),
                (&["doc-build"], "doc", 2),
                (&["deny"], "deny", 1),
                (&["msrv"], "test", 2),
                (&["kani"], "kani", 1),
                (&["skill-diff"], "clippy", 2),
                (&["mutants", "--list"], "--list", 1),
                (&["verus-mutants", "--dry"], "--dry", 2),
                (&["rti", "--flag"], "--flag", 1),
                (&["rti-all", "--flag"], "--all-functions", 1),
                (&["fuzz"], "-max_total_time=15", 4),
                (&["fuzz", "fuzz_path_and_url"], "fuzz_path_and_url", 1),
                (&["fuzz", "fuzz_path_and_url", "30"], "-max_total_time=30", 1),
                (&["skill-fuzz"], "-max_total_time=15", 1),
                (&["skill-fuzz", "42"], "-max_total_time=42", 1),
            ];
            for &(cli, expected_arg, expected_calls) in cases {
                let mut r = FakeRunner::default();
                let (code, _, err) = call(&manifest_dir, cli, &mut r);
                assert_eq!(code, ExitCode::SUCCESS, "cmd={cli:?}, err={err}");
                assert_eq!(r.status_calls.len(), expected_calls, "cmd={cli:?}");
                assert!(
                    r.status_calls.iter().any(|c| c.args.iter().any(|a| a == expected_arg)),
                    "cmd={cli:?} missing `{expected_arg}` in {:?}",
                    r.status_calls
                );
            }

            // Output-based commands: docs, verus-core, verus-consumer, verus, plain-consumers, consumers.
            let mut docs_r = FakeRunner::default();
            docs_r.push_output(Ok(CommandOutput {
                success: true,
                stdout: "README.md\0".to_owned(),
                stderr: String::new(),
            }));
            assert_eq!(call(&manifest_dir, &["docs"], &mut docs_r).0, ExitCode::SUCCESS);
            assert_eq!(docs_r.status_calls[0].program, "mado");

            let mut vc_r = FakeRunner::default();
            assert_eq!(call(&manifest_dir, &["verus-core"], &mut vc_r).0, ExitCode::SUCCESS);
            assert_eq!(vc_r.output_calls.len(), 3);

            let mut vcon_r = FakeRunner::default();
            assert_eq!(call(&manifest_dir, &["verus-consumer"], &mut vcon_r).0, ExitCode::SUCCESS);
            assert_eq!(vcon_r.output_calls.len(), 1);

            let mut verus_all_r = FakeRunner::default();
            assert_eq!(call(&manifest_dir, &["verus"], &mut verus_all_r).0, ExitCode::SUCCESS);
            assert_eq!(verus_all_r.output_calls.len(), 4);

            let mut pc_r = FakeRunner::default();
            assert_eq!(call(&manifest_dir, &["plain-consumers"], &mut pc_r).0, ExitCode::SUCCESS);
            assert_eq!(pc_r.output_calls.len(), 2);

            let mut con_r = FakeRunner::default();
            assert_eq!(call(&manifest_dir, &["consumers"], &mut con_r).0, ExitCode::SUCCESS);
            assert_eq!(con_r.output_calls.len(), 6);

            // In-process commands: verify, plan-check, shell-lint, coverage, llms-full, llms-full --check, llms-full-check, ci.
            let missing = || {
                Ok(CommandOutput { success: false, stdout: String::new(), stderr: String::new() })
            };
            let mut vr = FakeRunner::default();
            assert_eq!(call(&manifest_dir, &["verify"], &mut vr).0, ExitCode::SUCCESS);

            let mut plan_r = FakeRunner::default();
            plan_r.push_output(missing());
            assert_eq!(call(&manifest_dir, &["plan-check"], &mut plan_r).0, ExitCode::SUCCESS);
            assert_eq!(plan_r.output_calls.len(), 1);

            let mut slr = FakeRunner::default();
            slr.push_output(missing());
            assert_eq!(call(&manifest_dir, &["shell-lint"], &mut slr).0, ExitCode::SUCCESS);
            assert_ne!(slr.stdin_calls.len(), 0);

            let mut covr = FakeRunner::default();
            covr.push_status(Err("cov_fail".to_owned()));
            let (cov_c, _, cov_e) = call(&manifest_dir, &["coverage"], &mut covr);
            assert_eq!(cov_c, ExitCode::FAILURE);
            assert!(cov_e.contains("cov_fail"));

            let mut lr = FakeRunner::default();
            assert_eq!(call(&manifest_dir, &["llms-full"], &mut lr).0, ExitCode::SUCCESS);
            assert_eq!(
                call(&manifest_dir, &["llms-full", "--check"], &mut lr).0,
                ExitCode::SUCCESS
            );
            assert_eq!(call(&manifest_dir, &["llms-full-check"], &mut lr).0, ExitCode::SUCCESS);

            let mut cir = FakeRunner::default();
            cir.push_output(Ok(CommandOutput {
                success: true,
                stdout: String::new(),
                stderr: String::new(),
            }));
            cir.push_output(missing());
            cir.push_output(missing());
            cir.push_output(Ok(CommandOutput {
                success: true,
                stdout: "README.md\0".to_owned(),
                stderr: String::new(),
            }));
            assert_eq!(call(&manifest_dir, &["ci"], &mut cir).0, ExitCode::SUCCESS);
            assert_eq!(cir.status_calls.len(), 25);
        }

        #[derive(Default)]
        struct ScriptedWriter {
            written: Vec<u8>,
            write_error: Option<io::ErrorKind>,
            flush_error: Option<io::ErrorKind>,
        }

        impl io::Write for ScriptedWriter {
            fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
                if let Some(kind) = self.write_error {
                    Err(kind.into())
                } else {
                    self.written.extend_from_slice(buf);
                    Ok(buf.len())
                }
            }

            fn flush(&mut self) -> io::Result<()> {
                self.flush_error.map_or(Ok(()), |kind| Err(kind.into()))
            }
        }

        fn call_with_writer(cli: &[&str], out: &mut ScriptedWriter) -> (ExitCode, String) {
            let mut err = Vec::new();
            let mut r = FakeRunner::default();
            let code = run_main(Path::new("/repo/xtask"), &args(cli), &mut r, out, &mut err);
            assert_eq!(r.status_calls.len(), 0);
            assert_eq!(r.output_calls.len(), 0);
            (code, String::from_utf8(err).unwrap())
        }

        #[test]
        fn help_fails_with_diagnostic_when_stdout_write_or_flush_fails() {
            let usage = usage_text();
            let cases = [
                (Some(io::ErrorKind::BrokenPipe), None, io::ErrorKind::BrokenPipe, &b""[..]),
                (Some(io::ErrorKind::PermissionDenied), None, io::ErrorKind::PermissionDenied, b""),
                (
                    None,
                    Some(io::ErrorKind::StorageFull),
                    io::ErrorKind::StorageFull,
                    usage.as_bytes(),
                ),
            ];
            for (write_error, flush_error, kind, written) in cases {
                let mut out =
                    ScriptedWriter { write_error, flush_error, ..ScriptedWriter::default() };
                let (code, err) = call_with_writer(&["--help"], &mut out);
                assert_eq!(code, ExitCode::FAILURE, "kind={kind:?}");
                assert_eq!(out.written, written, "kind={kind:?}");
                assert_eq!(
                    err,
                    format!("xtask error: failed to write usage text: {}\n", io::Error::from(kind))
                );
            }
        }

        #[test]
        fn help_writes_exact_usage_and_unknown_command_still_fails_on_failing_writer() {
            let mut ok = ScriptedWriter::default();
            let (ok_code, ok_err) = call_with_writer(&["--help"], &mut ok);
            assert_eq!(ok_code, ExitCode::SUCCESS);
            assert_eq!(ok_err, "");
            assert_eq!(ok.written, usage_text().into_bytes());

            let mut broken = ScriptedWriter {
                write_error: Some(io::ErrorKind::BrokenPipe),
                ..ScriptedWriter::default()
            };
            let (code, err) = call_with_writer(&["not-a-cmd"], &mut broken);
            assert_eq!(code, ExitCode::FAILURE);
            assert_eq!(err, "xtask error: unknown xtask command `not-a-cmd`\n");
            assert_eq!(broken.written, b"");
        }
    }
}

#[cfg(test)]
mod proptests {
    mod verify_justfile_parity {
        use std::fs;
        use std::path::Path;

        use proptest::prelude::*;

        use super::super::{valid_justfile_text, verify_justfile_parity};
        use crate::cmd::test_support::create_valid_fixture_repo;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 16,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn verifies_parity_and_reports_all_parse_and_drift_failures(
                bad_summary in proptest::string::string_regex("[A-Za-z0-9]{1,20}")
                    .expect("valid pattern"),
                bad_line in proptest::string::string_regex("[a-z]{1,12}").expect("valid pattern"),
            ) {
                let repo = create_valid_fixture_repo("verin_jfp_prop");
                prop_assert!(verify_justfile_parity(repo.path()).is_ok());
                prop_assert!(verify_justfile_parity(Path::new("/nonexistent/verin-jfp")).is_err());

                fs::write(repo.path().join("justfile"), format!("{bad_line}\n")).unwrap();
                prop_assert!(verify_justfile_parity(repo.path()).unwrap_err().contains("malformed"));

                fs::write(repo.path().join("justfile"), ": body\n").unwrap();
                prop_assert!(verify_justfile_parity(repo.path()).unwrap_err().contains("empty recipe name"));

                fs::write(
                    repo.path().join("justfile"),
                    "# stale\nset shell := [\"bash\", \"-c\"]\ncheck:\n    echo ok\n",
                )
                .unwrap();
                prop_assert!(verify_justfile_parity(repo.path()).unwrap_err().contains("missing a `# <summary>`"));

                let commented = valid_justfile_text().replacen(
                    "check:\n",
                    &format!("[group(\"{bad_summary}\")] # {bad_summary}\ncheck:\n"),
                    1,
                );
                fs::write(repo.path().join("justfile"), commented).unwrap();
                prop_assert_eq!(verify_justfile_parity(repo.path()), Ok(()));

                for (attr, needle) in [
                    (format!("[doc('{bad_summary}')]"), "forbidden `doc` attribute"),
                    (
                        format!("[group('''a'b'''), doc('{bad_summary}'), group('''c'd''')]"),
                        "triple quotes",
                    ),
                    (format!("[group('{bad_summary}]"), "unbalanced quote or bracket"),
                ] {
                    let source = valid_justfile_text()
                        .replacen("check:\n", &format!("{attr}\ncheck:\n"), 1);
                    fs::write(repo.path().join("justfile"), source).unwrap();
                    prop_assert!(verify_justfile_parity(repo.path()).unwrap_err().contains(needle));
                }

                let assigned = valid_justfile_text().replacen(
                    "check:\n    cargo xtask check\n",
                    &format!("check := \"{bad_summary}\"\n"),
                    1,
                );
                fs::write(repo.path().join("justfile"), assigned).unwrap();
                prop_assert!(
                    verify_justfile_parity(repo.path())
                        .unwrap_err()
                        .contains("unsupported variable assignment")
                );

                let drifted = valid_justfile_text().replacen(
                    "Check rustfmt formatting across workspace and xtask",
                    &bad_summary,
                    1,
                );
                fs::write(repo.path().join("justfile"), drifted).unwrap();
                let err = verify_justfile_parity(repo.path()).unwrap_err();
                prop_assert!(err.contains("index 1:") && !err.contains("index 0:"));
            }
        }
    }

    mod run_main {
        use std::path::Path;
        use std::process::ExitCode;

        use proptest::prelude::*;

        use super::super::{XtaskCommand, command_docs, run_main};
        use crate::cmd::CommandOutput;
        use crate::cmd::test_support::{FakeRunner, create_valid_fixture_repo};
        use crate::tasks::FuzzTarget;

        fn call(
            manifest_dir: &Path,
            cli: &[String],
            runner: &mut FakeRunner,
        ) -> (ExitCode, String, String) {
            let mut out = Vec::new();
            let mut err = Vec::new();
            let code = run_main(manifest_dir, cli, runner, &mut out, &mut err);
            (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
        }

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 8,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn routes_all_commands_help_and_errors_for_any_valid_parameters(
                secs in any::<crate::tasks::FuzzSeconds>(),
                too_big in 86_401u32..=200_000u32,
                target in any::<FuzzTarget>(),
                unknown in proptest::string::string_regex("zzz_[a-z]{1,10}")
                    .expect("valid pattern"),
            ) {
                let repo = create_valid_fixture_repo("verin_rm_prop");
                let manifest_dir = repo.path().join("xtask");

                let mut r0 = FakeRunner::default();
                let (c0, o0, e0) = call(Path::new("/"), &["check".to_owned()], &mut r0);
                prop_assert_eq!(c0, ExitCode::FAILURE);
                prop_assert_eq!(o0, "");
                prop_assert!(e0.contains("failed to resolve repository root"));

                for help in [vec![], vec!["-h".to_owned()], vec!["--help".to_owned()], vec!["help".to_owned()]] {
                    let mut hr = FakeRunner::default();
                    let (c, o, e) = call(&manifest_dir, &help, &mut hr);
                    prop_assert_eq!(c, ExitCode::SUCCESS);
                    prop_assert_eq!(e, "");
                    for heading in [
                        "Core verification & development:",
                        "Formal verification & downstream consumers:",
                        "Opt-in deep assurance:",
                    ] {
                        prop_assert!(o.contains(heading));
                    }
                    let docs = command_docs();
                    let indented_lines = o.lines().filter(|l| l.starts_with("  ")).count();
                    prop_assert_eq!(indented_lines, XtaskCommand::members().len());
                    for &cmd in XtaskCommand::members() {
                        prop_assert!(o.contains(docs[cmd].synopsis));
                        prop_assert!(o.contains(docs[cmd].summary));
                    }
                }

                let mut ur = FakeRunner::default();
                let (uc, uo, ue) = call(&manifest_dir, std::slice::from_ref(&unknown), &mut ur);
                prop_assert_eq!(uc, ExitCode::FAILURE);
                prop_assert!(uo.contains("Usage: cargo xtask"));
                prop_assert!(ue.contains("unknown xtask command"));

                // Every no-arg command rejects extra args without printing usage.
                let no_arg = [
                    "check", "fmt-check", "lint", "feature-matrix", "ui-tests", "examples", "docs", "doc-build",
                    "verify", "plan-check", "shell-lint", "coverage", "llms-full-check", "ci", "verus-core",
                    "verus-consumer", "verus", "plain-consumers", "consumers", "deny", "msrv",
                    "kani", "skill-diff",
                ];
                for cmd in no_arg {
                    let mut er = FakeRunner::default();
                    let (c, o, e) = call(&manifest_dir, &[cmd.to_owned(), "x".to_owned()], &mut er);
                    prop_assert_eq!(c, ExitCode::FAILURE);
                    prop_assert_eq!(o, "");
                    prop_assert!(e.contains("does not accept extra arguments"));
                }

                // Invalid parameterized invocations.
                let too_big_s = too_big.to_string();
                let target = target.as_str().to_owned();
                let secs_s = secs.as_inner().to_string();
                for bad in [
                    vec!["test".to_owned(), "--bad".to_owned()],
                    vec!["llms-full".to_owned(), "--bad".to_owned()],
                    vec!["mutants".to_owned(), String::new()],
                    vec!["verus-mutants".to_owned(), String::new()],
                    vec!["rti".to_owned(), String::new()],
                    vec!["rti-all".to_owned(), String::new()],
                    vec!["fuzz".to_owned(), "bad".to_owned()],
                    vec!["fuzz".to_owned(), "bad".to_owned(), secs_s.clone()],
                    vec!["fuzz".to_owned(), target.clone(), too_big_s.clone()],
                    vec!["fuzz".to_owned(), target.clone(), "abc".to_owned()],
                    vec!["fuzz".to_owned(), target.clone(), secs_s.clone(), "x".to_owned()],
                    vec!["skill-fuzz".to_owned(), too_big_s],
                    vec!["skill-fuzz".to_owned(), "abc".to_owned()],
                    vec!["skill-fuzz".to_owned(), secs_s.clone(), "x".to_owned()],
                ] {
                    let mut br = FakeRunner::default();
                    let (c, o, _) = call(&manifest_dir, &bad, &mut br);
                    prop_assert_eq!(c, ExitCode::FAILURE);
                    prop_assert_eq!(o, "");
                }

                // Dispatch every single command cleanly.
                let status_cmds: &[(&[&str], &str, usize)] = &[
                    (&["check"], "check", 2),
                    (&["fmt-check"], "fmt", 2),
                    (&["lint"], "clippy", 3),
                    (&["feature-matrix"], "schema_and_proptest", 11),
                    (&["test"], "test", 4),
                    (&["test", "--skip-ui"], "--skip", 4),
                    (&["ui-tests"], "compile_fail", 2),
                    (&["examples"], "--example", 2),
                    (&["doc-build"], "doc", 2),
                    (&["deny"], "deny", 1),
                    (&["msrv"], "test", 2),
                    (&["kani"], "kani", 1),
                    (&["skill-diff"], "clippy", 2),
                    (&["mutants", "--list"], "--list", 1),
                    (&["verus-mutants", "--dry"], "--dry", 2),
                    (&["rti", "--flag"], "--flag", 1),
                    (&["rti-all", "--flag"], "--all-functions", 1),
                    (&["fuzz"], "-max_total_time=15", 4),
                    (&["skill-fuzz"], "-max_total_time=15", 1),
                ];
                for &(cli, expected_arg, expected_calls) in status_cmds {
                    let owned: Vec<String> = cli.iter().map(|s| (*s).to_owned()).collect();
                    let mut r = FakeRunner::default();
                    let (c, _, _) = call(&manifest_dir, &owned, &mut r);
                    prop_assert_eq!(c, ExitCode::SUCCESS);
                    prop_assert_eq!(r.status_calls.len(), expected_calls);
                    prop_assert!(r.status_calls.iter().any(|x| x.args.iter().any(|a| a == expected_arg)));
                }

                let mut f1 = FakeRunner::default();
                prop_assert_eq!(
                    call(&manifest_dir, &["fuzz".to_owned(), target.clone()], &mut f1).0,
                    ExitCode::SUCCESS
                );
                prop_assert_eq!(f1.status_calls.len(), 1);

                let mut f2 = FakeRunner::default();
                prop_assert_eq!(
                    call(&manifest_dir, &["fuzz".to_owned(), target, secs_s.clone()], &mut f2).0,
                    ExitCode::SUCCESS
                );
                let expected_time = format!("-max_total_time={secs}");
                prop_assert!(f2.status_calls[0].args.contains(&expected_time));

                let mut sf = FakeRunner::default();
                prop_assert_eq!(
                    call(&manifest_dir, &["skill-fuzz".to_owned(), secs_s], &mut sf).0,
                    ExitCode::SUCCESS
                );
                prop_assert!(sf.status_calls[0].args.contains(&expected_time));

                let mut dr = FakeRunner::default();
                dr.push_output(Ok(CommandOutput { success: true, stdout: "README.md\0".to_owned(), stderr: String::new() }));
                prop_assert_eq!(call(&manifest_dir, &["docs".to_owned()], &mut dr).0, ExitCode::SUCCESS);
                prop_assert_eq!(dr.status_calls[0].program.as_str(), "mado");

                let mut vc = FakeRunner::default();
                prop_assert_eq!(call(&manifest_dir, &["verus-core".to_owned()], &mut vc).0, ExitCode::SUCCESS);
                prop_assert_eq!(vc.output_calls.len(), 3);

                let mut vcon = FakeRunner::default();
                prop_assert_eq!(call(&manifest_dir, &["verus-consumer".to_owned()], &mut vcon).0, ExitCode::SUCCESS);
                prop_assert_eq!(vcon.output_calls.len(), 1);

                let mut v = FakeRunner::default();
                prop_assert_eq!(call(&manifest_dir, &["verus".to_owned()], &mut v).0, ExitCode::SUCCESS);
                prop_assert_eq!(v.output_calls.len(), 4);

                let mut pc = FakeRunner::default();
                prop_assert_eq!(call(&manifest_dir, &["plain-consumers".to_owned()], &mut pc).0, ExitCode::SUCCESS);
                prop_assert_eq!(pc.output_calls.len(), 2);

                let mut con = FakeRunner::default();
                prop_assert_eq!(call(&manifest_dir, &["consumers".to_owned()], &mut con).0, ExitCode::SUCCESS);
                prop_assert_eq!(con.output_calls.len(), 6);

                let mut vr = FakeRunner::default();
                prop_assert_eq!(call(&manifest_dir, &["verify".to_owned()], &mut vr).0, ExitCode::SUCCESS);

                let mut pcr = FakeRunner::default();
                pcr.push_output(Ok(CommandOutput { success: false, stdout: String::new(), stderr: String::new() }));
                prop_assert_eq!(call(&manifest_dir, &["plan-check".to_owned()], &mut pcr).0, ExitCode::SUCCESS);
                prop_assert_eq!(pcr.output_calls.len(), 1);

                let mut slr = FakeRunner::default();
                slr.push_output(Ok(CommandOutput { success: false, stdout: String::new(), stderr: String::new() }));
                prop_assert_eq!(call(&manifest_dir, &["shell-lint".to_owned()], &mut slr).0, ExitCode::SUCCESS);
                prop_assert!(!slr.stdin_calls.is_empty());

                let mut covr = FakeRunner::default();
                covr.push_status(Err("cov".to_owned()));
                prop_assert_eq!(call(&manifest_dir, &["coverage".to_owned()], &mut covr).0, ExitCode::FAILURE);

                let mut lr = FakeRunner::default();
                prop_assert_eq!(call(&manifest_dir, &["llms-full".to_owned()], &mut lr).0, ExitCode::SUCCESS);
                prop_assert_eq!(call(&manifest_dir, &["llms-full".to_owned(), "--check".to_owned()], &mut lr).0, ExitCode::SUCCESS);
                prop_assert_eq!(call(&manifest_dir, &["llms-full-check".to_owned()], &mut lr).0, ExitCode::SUCCESS);

                let mut cir = FakeRunner::default();
                cir.push_output(Ok(CommandOutput { success: true, stdout: String::new(), stderr: String::new() }));
                cir.push_output(Ok(CommandOutput { success: false, stdout: String::new(), stderr: String::new() }));
                cir.push_output(Ok(CommandOutput { success: false, stdout: String::new(), stderr: String::new() }));
                cir.push_output(Ok(CommandOutput { success: true, stdout: "README.md\0".to_owned(), stderr: String::new() }));
                prop_assert_eq!(call(&manifest_dir, &["ci".to_owned()], &mut cir).0, ExitCode::SUCCESS);
                prop_assert_eq!(cir.status_calls.len(), 25);
            }
        }
    }
}
