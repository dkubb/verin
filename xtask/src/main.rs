//! Self-hosted `xtask` automation runner for `verin`.

mod cmd;
mod coverage;
mod examples;
mod llms_full;
mod shell_lint;
mod tasks;
mod verify;

use std::env;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use verin::TotalMap;

use crate::cmd::ExtraArgs;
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UsageSection {
    Core,
    Formal,
    Deep,
}

impl UsageSection {
    const ALL: [Self; 3] = [Self::Core, Self::Formal, Self::Deep];

    const fn heading(self) -> &'static str {
        match self {
            Self::Core => "Core verification & development:",
            Self::Formal => "Formal verification & downstream consumers:",
            Self::Deep => "Opt-in deep assurance:",
        }
    }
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
            D::formal("verus-consumer", "Run Verus formal verification on tests/verus_consumer")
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
        C::Msrv => D::formal("msrv", "Verify MSRV 1.85.0 on standalone plain_consumer"),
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
    for section in UsageSection::ALL {
        let _ = write!(out, "\n{}\n", section.heading());
        for &cmd in XtaskCommand::members() {
            let doc = docs[cmd];
            if doc.section == section {
                let _ = writeln!(out, "  {:<24} {}", doc.synopsis, doc.summary);
            }
        }
    }
    out
}

fn print_usage() {
    print!("{}", usage_text());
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
            continue;
        }
        if raw_line.starts_with("set ") {
            pending_doc = None;
            continue;
        }

        let Some(head) = trimmed.split(':').next() else {
            return Err(format!("justfile: malformed recipe header `{trimmed}`"));
        };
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

pub(crate) fn verify_justfile_parity(root: &Path) -> Result<(), String> {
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
    for idx in 0..len {
        let got = parsed.get(idx);
        let want = expected.get(idx);
        if got != want {
            diffs.push(format!("  index {idx}: justfile={got:?} != xtask={want:?}"));
        }
    }
    Err(format!(
        "justfile recipes/descriptions drifted from xtask `command_docs()`:\n{}",
        diffs.join("\n")
    ))
}

fn repo_root() -> Result<PathBuf, String> {
    Path::new(env!("CARGO_MANIFEST_DIR"))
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
    Test(TestScope),
    UiTests,
    Examples,
    Docs,
    DocBuild,
    Verify,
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

#[allow(clippy::too_many_lines)]
fn parse_cli(args: &[String]) -> Result<CliRequest, String> {
    let Some((raw_cmd, rest)) = args.split_first() else {
        return Ok(CliRequest::Help);
    };
    if HelpFlag::parse(raw_cmd).is_ok() {
        return Ok(CliRequest::Help);
    }
    let cmd =
        XtaskCommand::parse(raw_cmd).map_err(|_| format!("unknown xtask command `{raw_cmd}`"))?;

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
        XtaskCommand::Test => match rest {
            [] => Ok(CliRequest::Test(TestScope::Full)),
            [flag] if TestFlag::parse(flag) == Ok(TestFlag::SkipUi) => {
                Ok(CliRequest::Test(TestScope::SkipUi))
            }
            _ => Err(format!("`cargo xtask test` only accepts optional `--skip-ui`, got {rest:?}")),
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
            _ => Err(format!(
                "`cargo xtask llms-full` only accepts optional `--check`, got {rest:?}"
            )),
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
            _ => Err(format!(
                "`cargo xtask fuzz` accepts at most `[target] [seconds]`, got {rest:?}"
            )),
        },
        XtaskCommand::SkillFuzz => match rest {
            [] => Ok(CliRequest::SkillFuzz(DEFAULT_FUZZ_SECONDS)),
            [seconds] => Ok(CliRequest::SkillFuzz(parse_fuzz_seconds(seconds)?)),
            _ => Err(format!("`cargo xtask skill-fuzz` accepts at most `[seconds]`, got {rest:?}")),
        },
    }
}

fn dispatch(root: &Path, args: &[String]) -> Result<(), String> {
    let req = match parse_cli(args) {
        Ok(req) => req,
        Err(err) => {
            if err.starts_with("unknown xtask command") {
                print_usage();
            }
            return Err(err);
        }
    };

    match req {
        CliRequest::Help => {
            print_usage();
            Ok(())
        }
        CliRequest::Check => tasks::check(root),
        CliRequest::FmtCheck => tasks::fmt_check(root),
        CliRequest::Lint => tasks::lint(root),
        CliRequest::Test(scope) => tasks::test(root, scope),
        CliRequest::UiTests => tasks::ui_tests(root),
        CliRequest::Examples => examples::run(root),
        CliRequest::Docs => tasks::docs(root),
        CliRequest::DocBuild => tasks::doc_build(root),
        CliRequest::Verify => verify::run(root),
        CliRequest::ShellLint => shell_lint::run(root),
        CliRequest::Coverage => tasks::run_coverage(root),
        CliRequest::LlmsFull(mode) => llms_full::run(root, mode),
        CliRequest::Ci => tasks::ci(root),
        CliRequest::VerusCore => tasks::verus_core(root),
        CliRequest::VerusConsumer => tasks::verus_consumer(root),
        CliRequest::Verus => tasks::verus(root),
        CliRequest::PlainConsumers => tasks::plain_consumers(root),
        CliRequest::Consumers => tasks::consumers(root),
        CliRequest::Deny => tasks::deny(root),
        CliRequest::Msrv => tasks::msrv(root),
        CliRequest::Kani => tasks::kani(root),
        CliRequest::SkillDiff => tasks::skill_diff(root),
        CliRequest::Mutants(extra) => tasks::mutants(root, &extra),
        CliRequest::VerusMutants(extra) => tasks::verus_mutants(root, &extra),
        CliRequest::Rti(scope, extra) => tasks::rti(root, scope, &extra),
        CliRequest::Fuzz { target, seconds } => tasks::fuzz(root, target, seconds),
        CliRequest::SkillFuzz(seconds) => tasks::skill_fuzz(root, seconds),
    }
}

fn main() -> ExitCode {
    let root = match repo_root() {
        Ok(path) => path,
        Err(err) => {
            eprintln!("xtask error: {err}");
            return ExitCode::FAILURE;
        }
    };
    let args: Vec<String> = env::args().skip(1).collect();
    match dispatch(&root, &args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("xtask error: {err}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    mod usage_text {
        use super::super::{XtaskCommand, usage_text};

        #[test]
        fn documents_every_xtask_command() {
            let usage = usage_text();
            for cmd in XtaskCommand::members() {
                assert!(
                    usage.contains(cmd.as_str()),
                    "usage missing command `{}`:\n{usage}",
                    cmd.as_str()
                );
            }
        }
    }

    mod verify_justfile_parity {
        use super::super::{repo_root, verify_justfile_parity};

        #[test]
        fn matches_repository_justfile_in_order_and_summary() {
            let root = repo_root().unwrap();
            verify_justfile_parity(&root).unwrap();
        }
    }

    mod parse_justfile_recipe_docs {
        use super::super::parse_justfile_recipe_docs;

        #[test]
        fn parses_documented_recipes_and_rejects_undocumented_ones() {
            let ok = parse_justfile_recipe_docs(
                "set shell := [\"bash\", \"-c\"]\n\ndefault:\n    just --list\n\n# Fast check\ncheck:\n    cargo xtask check\n",
            )
            .unwrap();
            assert_eq!(ok, vec![("check".to_owned(), "Fast check".to_owned())]);

            let err = parse_justfile_recipe_docs("check:\n    cargo xtask check\n").unwrap_err();
            assert!(err.contains("missing a `# <summary>` doc comment"));
        }
    }

    mod parse_cli {
        use super::super::{CliRequest, parse_cli};
        use crate::llms_full::LlmsFullMode;
        use crate::tasks::{FuzzSeconds, FuzzTarget, FuzzTargetSelection, TestScope};

        fn args(items: &[&str]) -> Vec<String> {
            items.iter().map(|s| (*s).to_owned()).collect()
        }

        #[test]
        fn handles_typed_commands_and_rejects_bad_arguments() {
            assert_eq!(parse_cli(&[]), Ok(CliRequest::Help));
            assert_eq!(parse_cli(&args(&["--help"])), Ok(CliRequest::Help));
            assert_eq!(
                parse_cli(&args(&["test", "--skip-ui"])),
                Ok(CliRequest::Test(TestScope::SkipUi))
            );
            assert_eq!(
                parse_cli(&args(&["llms-full", "--check"])),
                Ok(CliRequest::LlmsFull(LlmsFullMode::Check))
            );
            assert_eq!(
                parse_cli(&args(&["fuzz", "fuzz_path_and_url", "30"])),
                Ok(CliRequest::Fuzz {
                    target: FuzzTargetSelection::Single(FuzzTarget::PathAndUrl),
                    seconds: FuzzSeconds::const_new::<30>(),
                })
            );
            assert!(parse_cli(&args(&["unknown-cmd"])).is_err());
            assert!(parse_cli(&args(&["check", "extra"])).is_err());
            assert!(parse_cli(&args(&["test", "--bogus"])).is_err());
            assert!(parse_cli(&args(&["fuzz", "not_a_target"])).is_err());
            assert!(parse_cli(&args(&["fuzz", "all", "0"])).is_err());
            assert!(parse_cli(&args(&["fuzz", "all", "86401"])).is_err());
        }
    }
}

#[cfg(test)]
mod proptests {
    mod usage_text {
        use proptest::prelude::*;

        use super::super::{XtaskCommand, usage_text};

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn always_mentions_every_command_wire_name(idx in 0usize..XtaskCommand::members().len()) {
                let cmd = XtaskCommand::members()[idx];
                prop_assert!(usage_text().contains(cmd.as_str()));
            }
        }
    }

    mod verify_justfile_parity {
        use proptest::prelude::*;

        use super::super::{repo_root, verify_justfile_parity};

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 8,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn repository_justfile_parity_always_holds(_seed in 0u8..8u8) {
                let root = repo_root().unwrap();
                prop_assert!(verify_justfile_parity(&root).is_ok());
            }
        }
    }

    mod parse_justfile_recipe_docs {
        use proptest::prelude::*;

        use super::super::parse_justfile_recipe_docs;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn extracts_recipe_name_and_summary_comment(
                name in "[a-z][a-z0-9-]{0,16}",
                summary in "[A-Za-z0-9][A-Za-z0-9 _-]{0,32}",
            ) {
                prop_assume!(name != "default");
                let summary_trimmed = summary.trim().to_owned();
                prop_assume!(!summary_trimmed.is_empty());
                let src = format!("# {summary_trimmed}\n{name}:\n    cargo xtask {name}\n");
                let parsed = parse_justfile_recipe_docs(&src).unwrap();
                prop_assert_eq!(parsed, vec![(name, summary_trimmed)]);
            }
        }
    }

    mod parse_cli {
        use proptest::prelude::*;

        use super::super::{CliRequest, parse_cli};
        use crate::tasks::{FuzzSeconds, FuzzTarget, FuzzTargetSelection};

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn accepts_valid_fuzz_seconds_and_rejects_out_of_range(
                valid in 1u32..=86_400u32,
                too_big in 86_401u32..=200_000u32,
                target_idx in 0usize..FuzzTarget::members().len(),
            ) {
                let target = FuzzTarget::members()[target_idx];
                let ok_args = vec![
                    "fuzz".to_owned(),
                    target.as_str().to_owned(),
                    valid.to_string(),
                ];
                prop_assert_eq!(
                    parse_cli(&ok_args),
                    Ok(CliRequest::Fuzz {
                        target: FuzzTargetSelection::Single(target),
                        seconds: FuzzSeconds::try_new(valid).unwrap(),
                    })
                );

                let bad_args = vec!["fuzz".to_owned(), "all".to_owned(), too_big.to_string()];
                prop_assert!(parse_cli(&bad_args).is_err());
            }
        }
    }
}
