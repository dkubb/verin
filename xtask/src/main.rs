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
    const fn new(section: UsageSection, synopsis: &'static str, summary: &'static str) -> Self {
        Self { section, synopsis, summary }
    }
}

fn command_docs() -> TotalMap<XtaskCommand, CommandDoc> {
    use UsageSection::{Core, Deep, Formal};
    use XtaskCommand as C;

    TotalMap::from_fn(|cmd| match cmd {
        C::Check => CommandDoc::new(Core, "check", "Fast type-check across workspace and xtask"),
        C::FmtCheck => {
            CommandDoc::new(Core, "fmt-check", "Check rustfmt across workspace and xtask")
        }
        C::Lint => CommandDoc::new(
            Core,
            "lint",
            "Run clippy (--all-features, --no-default-features, xtask)",
        ),
        C::Test => CommandDoc::new(Core, "test [--skip-ui]", "Run workspace and xtask tests"),
        C::UiTests => {
            CommandDoc::new(Core, "ui-tests", "Run trybuild compile-fail and pass UI suite")
        }
        C::Examples => CommandDoc::new(Core, "examples", "Build and run every registered example"),
        C::Docs => CommandDoc::new(Core, "docs", "Check markdown formatting with mado"),
        C::DocBuild => CommandDoc::new(Core, "doc-build", "Build rustdoc with warnings denied"),
        C::Verify => {
            CommandDoc::new(Core, "verify", "Run AST hygiene and Verus TCB manifest verifier")
        }
        C::ShellLint => CommandDoc::new(
            Core,
            "shell-lint",
            "Run shellcheck, shfmt, and strict-shell parity checks",
        ),
        C::Coverage => {
            CommandDoc::new(Core, "coverage", "Enforce 100.00% 4-axis coverage via llvm-cov JSON")
        }
        C::LlmsFull => CommandDoc::new(
            Core,
            "llms-full [--check]",
            "Regenerate llms-full.txt (pass --check to verify)",
        ),
        C::LlmsFullCheck => {
            CommandDoc::new(Core, "llms-full-check", "Verify llms-full.txt is up to date")
        }
        C::Ci => CommandDoc::new(Core, "ci", "Run the full local PR verification gate"),
        C::VerusCore => {
            CommandDoc::new(Formal, "verus-core", "Run Verus verification on verin-core")
        }
        C::VerusConsumer => CommandDoc::new(
            Formal,
            "verus-consumer",
            "Run Verus verification on tests/verus_consumer",
        ),
        C::Verus => CommandDoc::new(
            Formal,
            "verus",
            "Run Verus verification on verin-core and verus_consumer",
        ),
        C::PlainConsumers => CommandDoc::new(
            Formal,
            "plain-consumers",
            "Verify plain_consumer and no_std_consumer (0 vstd)",
        ),
        C::Consumers => CommandDoc::new(
            Formal,
            "consumers",
            "Verify all three downstream consumers (Verus + plain + no_std)",
        ),
        C::Deny => CommandDoc::new(Formal, "deny", "Run cargo-deny supply-chain check"),
        C::Msrv => {
            CommandDoc::new(Formal, "msrv", "Verify MSRV 1.85.0 on standalone plain_consumer")
        }
        C::Kani => {
            CommandDoc::new(Formal, "kani", "Run Kani CBMC bit-precise proofs on verin-core")
        }
        C::SkillDiff => {
            CommandDoc::new(Formal, "skill-diff", "Run skills/verin-to-rust differential proptests")
        }
        C::Mutants => CommandDoc::new(Deep, "mutants [args]", "Run workspace cargo-mutants sweep"),
        C::VerusMutants => {
            CommandDoc::new(Deep, "verus-mutants [args]", "Run Verus proof-mutation sweep")
        }
        C::Rti => {
            CommandDoc::new(Deep, "rti [args]", "Run diff-scoped RTI coverage/mutation audit")
        }
        C::RtiAll => CommandDoc::new(
            Deep,
            "rti-all [args]",
            "Run full-workspace RTI coverage/mutation audit",
        ),
        C::Fuzz => CommandDoc::new(
            Deep,
            "fuzz [target] [seconds]",
            "Run cargo-fuzz targets (default: all, 15s)",
        ),
        C::SkillFuzz => CommandDoc::new(
            Deep,
            "skill-fuzz [seconds]",
            "Run skills/verin-to-rust fuzz target (default: 15s)",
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
    use super::{CliRequest, XtaskCommand, parse_cli, usage_text};
    use crate::llms_full::LlmsFullMode;
    use crate::tasks::{FuzzSeconds, FuzzTarget, FuzzTargetSelection, TestScope};

    fn args(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn usage_documents_every_xtask_command() {
        let usage = usage_text();
        for cmd in XtaskCommand::members() {
            assert!(
                usage.contains(cmd.as_str()),
                "usage missing command `{}`:\n{usage}",
                cmd.as_str()
            );
        }
    }

    #[test]
    fn parse_cli_handles_typed_commands_and_rejects_bad_arguments() {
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
