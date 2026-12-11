//! Self-hosted `xtask` automation runner for `verin`.

mod cmd;
mod coverage;
mod examples;
mod llms_full;
mod shell_lint;
mod tasks;
mod verify;

use std::env;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

fn repo_root() -> Result<PathBuf, String> {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| "failed to resolve repository root from CARGO_MANIFEST_DIR".to_owned())
}

fn print_usage() {
    println!(
        "\
Usage: cargo xtask <command> [args...]

Core verification & development:
  check             Fast type-check across workspace and xtask
  fmt-check         Check rustfmt across workspace and xtask
  lint              Run clippy (--all-features, --no-default-features, xtask)
  test [--skip-ui]  Run workspace and xtask tests
  ui-tests          Run trybuild compile-fail and pass UI suite
  examples          Build and run every registered example
  docs              Check markdown formatting with mado
  doc-build         Build rustdoc with warnings denied
  verify            Run AST hygiene and Verus TCB manifest verifier
  shell-lint        Run shellcheck, shfmt, and strict-shell parity checks
  coverage          Enforce 100.00% 4-axis coverage via llvm-cov JSON
  llms-full         Regenerate llms-full.txt (pass --check to verify)
  llms-full-check   Verify llms-full.txt is up to date
  ci                Run the full local PR verification gate

Formal verification & downstream consumers:
  verus-core        Run Verus verification on verin-core
  verus-consumer    Run Verus verification on tests/verus_consumer
  verus             Run Verus verification on verin-core and verus_consumer
  plain-consumers   Verify plain_consumer and no_std_consumer (0 vstd)
  consumers         Verify all three downstream consumers (Verus + plain + no_std)
  deny              Run cargo-deny supply-chain check
  msrv              Verify MSRV 1.85.0 on standalone plain_consumer
  kani              Run Kani CBMC bit-precise proofs on verin-core
  skill-diff        Run skills/verin-to-rust differential proptests

Opt-in deep assurance:
  mutants [args]           Run workspace cargo-mutants sweep
  verus-mutants [args]     Run Verus proof-mutation sweep
  rti [args]               Run diff-scoped RTI coverage/mutation audit
  rti-all [args]           Run full-workspace RTI coverage/mutation audit
  fuzz [target] [seconds]  Run cargo-fuzz targets (default: all 15)
  skill-fuzz [seconds]     Run skills/verin-to-rust fuzz target (default: 15)"
    );
}

#[verin::domain(1..)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FuzzSeconds(u64);

fn ensure_no_args(cmd: &str, rest: &[String]) -> Result<(), String> {
    if rest.is_empty() {
        Ok(())
    } else {
        Err(format!("`cargo xtask {cmd}` does not accept extra arguments: {rest:?}"))
    }
}

fn parse_fuzz_seconds(raw: &str) -> Result<String, String> {
    let parsed: u64 = raw.parse().map_err(|e| format!("invalid fuzz seconds `{raw}`: {e}"))?;
    let valid = FuzzSeconds::try_new(parsed)
        .map_err(|e| format!("fuzz seconds must be >= 1 (got `{raw}`): {e}"))?;
    Ok(valid.as_inner().to_string())
}

#[allow(clippy::too_many_lines)]
fn dispatch(root: &Path, args: &[String]) -> Result<(), String> {
    let Some((cmd, rest)) = args.split_first() else {
        print_usage();
        return Ok(());
    };

    match cmd.as_str() {
        "-h" | "--help" | "help" => {
            print_usage();
            Ok(())
        }
        "check" => {
            ensure_no_args(cmd, rest)?;
            tasks::check(root)
        }
        "fmt-check" => {
            ensure_no_args(cmd, rest)?;
            tasks::fmt_check(root)
        }
        "lint" => {
            ensure_no_args(cmd, rest)?;
            tasks::lint(root)
        }
        "test" => match rest {
            [] => tasks::test(root, false),
            [flag] if flag == "--skip-ui" => tasks::test(root, true),
            _ => Err(format!("`cargo xtask test` only accepts optional `--skip-ui`, got {rest:?}")),
        },
        "ui-tests" => {
            ensure_no_args(cmd, rest)?;
            tasks::ui_tests(root)
        }
        "examples" => {
            ensure_no_args(cmd, rest)?;
            examples::run(root)
        }
        "docs" => {
            ensure_no_args(cmd, rest)?;
            tasks::docs(root)
        }
        "doc-build" => {
            ensure_no_args(cmd, rest)?;
            tasks::doc_build(root)
        }
        "verify" => {
            ensure_no_args(cmd, rest)?;
            verify::run(root)
        }
        "shell-lint" => {
            ensure_no_args(cmd, rest)?;
            shell_lint::run(root)
        }
        "coverage" => {
            ensure_no_args(cmd, rest)?;
            tasks::run_coverage(root)
        }
        "verus-core" => {
            ensure_no_args(cmd, rest)?;
            tasks::verus_core(root)
        }
        "verus-consumer" => {
            ensure_no_args(cmd, rest)?;
            tasks::verus_consumer(root)
        }
        "verus" => {
            ensure_no_args(cmd, rest)?;
            tasks::verus(root)
        }
        "llms-full" => match rest {
            [] => llms_full::run(root, llms_full::LlmsFullMode::Write),
            [flag] if flag == "--check" => llms_full::run(root, llms_full::LlmsFullMode::Check),
            _ => Err(format!(
                "`cargo xtask llms-full` only accepts optional `--check`, got {rest:?}"
            )),
        },
        "llms-full-check" => {
            ensure_no_args(cmd, rest)?;
            llms_full::run(root, llms_full::LlmsFullMode::Check)
        }
        "plain-consumers" => {
            ensure_no_args(cmd, rest)?;
            tasks::plain_consumers(root)
        }
        "consumers" => {
            ensure_no_args(cmd, rest)?;
            tasks::consumers(root)
        }
        "deny" => {
            ensure_no_args(cmd, rest)?;
            tasks::deny(root)
        }
        "msrv" => {
            ensure_no_args(cmd, rest)?;
            tasks::msrv(root)
        }
        "kani" => {
            ensure_no_args(cmd, rest)?;
            tasks::kani(root)
        }
        "skill-diff" => {
            ensure_no_args(cmd, rest)?;
            tasks::skill_diff(root)
        }
        "mutants" => tasks::mutants(root, rest),
        "verus-mutants" => tasks::verus_mutants(root, rest),
        "rti" => tasks::rti(root, false, rest),
        "rti-all" => tasks::rti(root, true, rest),
        "fuzz" => match rest {
            [] => tasks::fuzz(root, "all", "15"),
            [target] => tasks::fuzz(root, target, "15"),
            [target, seconds] => {
                let secs = parse_fuzz_seconds(seconds)?;
                tasks::fuzz(root, target, &secs)
            }
            _ => Err(format!(
                "`cargo xtask fuzz` accepts at most `[target] [seconds]`, got {rest:?}"
            )),
        },
        "skill-fuzz" => match rest {
            [] => tasks::skill_fuzz(root, "15"),
            [seconds] => {
                let secs = parse_fuzz_seconds(seconds)?;
                tasks::skill_fuzz(root, &secs)
            }
            _ => Err(format!("`cargo xtask skill-fuzz` accepts at most `[seconds]`, got {rest:?}")),
        },
        "ci" => {
            ensure_no_args(cmd, rest)?;
            tasks::ci(root)
        }
        other => {
            print_usage();
            Err(format!("unknown xtask command `{other}`"))
        }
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
