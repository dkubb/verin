//! Fail-closed 4-axis (regions, functions, lines, branches) 100.00% coverage gate.
//!
//! Invokes `cargo llvm-cov --branch --json --summary-only --output-path ...`
//! and parses the LLVM JSON export directly into `verin` domain types and models.

use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::cmd::{
    CommandRunner, EnvArg, EnvVar, Program, StaticEnvValue, StdinMode, TempFileGuard,
    TempFilePrefix, Tool, ToolchainName,
};

#[verin::closed_set]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LlvmExportType {
    #[verin(wire = "llvm.coverage.json.export")]
    Export,
}

#[verin::domain(1..=10_000_000)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct NonZeroCount(u64);

#[verin::domain(0..=0)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ZeroMissed(u64);

#[verin::domain(0.0..=100.0)]
#[derive(Debug, Clone, Copy, PartialEq)]
struct CoveragePercent(f64);

#[verin::domain(100.0..=100.0)]
#[derive(Debug, Clone, Copy, PartialEq)]
struct FullPercent(f64);

#[verin::domain(bytes(1..=4096))]
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct CoverageFilePath(String);

#[verin::model]
#[verin::check(
    CoveredExceedsCount,
    "covered count must not exceed total count",
    exec = Self::covered_within_count
)]
#[derive(Debug, Clone, Copy, PartialEq)]
struct RawAxis {
    count: u64,
    covered: u64,
    percent: CoveragePercent,
}

impl RawAxis {
    #[allow(clippy::trivially_copy_pass_by_ref)]
    fn covered_within_count(count: &u64, covered: &u64, _percent: &CoveragePercent) -> bool {
        *covered <= *count
    }

    fn missed(&self) -> u64 {
        self.count - self.covered
    }
}

#[verin::model(no_proptest)]
#[verin::check(
    InconsistentCounts,
    "covered + notcovered must equal total count",
    exec = Self::counts_consistent
)]
#[derive(Debug, Clone, Copy, PartialEq)]
struct RawTrackedAxis {
    count: u64,
    covered: u64,
    notcovered: u64,
    percent: CoveragePercent,
}

impl RawTrackedAxis {
    #[allow(clippy::trivially_copy_pass_by_ref)]
    fn counts_consistent(
        count: &u64,
        covered: &u64,
        notcovered: &u64,
        _percent: &CoveragePercent,
    ) -> bool {
        covered.checked_add(*notcovered) == Some(*count)
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, verin::Value)]
struct RawSummary {
    regions: RawTrackedAxis,
    functions: RawAxis,
    lines: RawAxis,
    branches: RawTrackedAxis,
}

#[derive(Debug, Clone, Deserialize, Serialize, verin::Value)]
struct RawFileSummary {
    filename: CoverageFilePath,
    summary: RawSummary,
}

impl RawFileSummary {
    fn filename(&self) -> &CoverageFilePath {
        &self.filename
    }
}

#[verin::domain(
    len(1..=1024),
    distinct_by(RawFileSummary::filename, wire_key_preserving),
    no_proptest
)]
#[derive(Debug)]
struct InstrumentedFiles(Vec<RawFileSummary>);

#[derive(Debug, Deserialize, Serialize, verin::Value)]
struct RawExportData {
    files: InstrumentedFiles,
    totals: RawSummary,
}

#[verin::domain(len(1..=1), no_proptest)]
#[derive(Debug)]
struct SingleExportData(Vec<RawExportData>);

#[derive(Debug, Deserialize)]
struct RawCoverageReport {
    #[serde(rename = "type")]
    export_type: LlvmExportType,
    data: SingleExportData,
}

#[verin::model(no_proptest)]
#[verin::check(MissedItems, "covered count must equal total count", exec = Self::is_complete)]
#[derive(Debug, Clone, Copy, PartialEq)]
struct PassingAxis {
    count: NonZeroCount,
    covered: NonZeroCount,
    percent: FullPercent,
}

impl PassingAxis {
    #[allow(clippy::trivially_copy_pass_by_ref)]
    fn is_complete(count: &NonZeroCount, covered: &NonZeroCount, _percent: &FullPercent) -> bool {
        *covered.as_inner() == *count.as_inner()
    }

    fn parse_from_raw(raw: &RawAxis) -> Result<Self, String> {
        let total = *raw.count();
        let cov = *raw.covered();
        let pct = *raw.percent().as_inner();
        let count = NonZeroCount::try_new(total)
            .map_err(|e| format!("vacuous total count ({total}): {e}"))?;
        let covered =
            NonZeroCount::try_new(cov).map_err(|e| format!("covered={cov} of {total}: {e}"))?;
        let percent = FullPercent::try_new(pct).map_err(|e| format!("percent={pct:.2}%: {e}"))?;
        Self::try_new(count, covered, percent)
            .map_err(|e| format!("missed {} of {total} ({pct:.2}%): {e}", raw.missed()))
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct PassingTrackedAxis {
    count: NonZeroCount,
    notcovered: ZeroMissed,
    percent: FullPercent,
}

impl PassingTrackedAxis {
    fn count(&self) -> &NonZeroCount {
        &self.count
    }

    fn parse_from_raw(raw: &RawTrackedAxis) -> Result<Self, String> {
        let total = *raw.count();
        let cov = *raw.covered();
        let missed = *raw.notcovered();
        let pct = *raw.percent().as_inner();
        let count = NonZeroCount::try_new(total)
            .map_err(|e| format!("vacuous total count ({total}): {e}"))?;
        let _covered =
            NonZeroCount::try_new(cov).map_err(|e| format!("covered={cov} of {total}: {e}"))?;
        let notcovered =
            ZeroMissed::try_new(missed).map_err(|e| format!("missed={missed} of {total}: {e}"))?;
        let percent = FullPercent::try_new(pct).map_err(|e| format!("percent={pct:.2}%: {e}"))?;
        Ok(Self { count, notcovered, percent })
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct PassingCoverageTotals {
    regions: PassingTrackedAxis,
    functions: PassingAxis,
    lines: PassingAxis,
    branches: PassingTrackedAxis,
}

/// Parses an `llvm-cov --branch --json --summary-only` payload into proof-carrying
/// 100.00% 4-axis totals.
fn parse_coverage_json(json_str: &str) -> Result<PassingCoverageTotals, String> {
    let report: RawCoverageReport =
        serde_json::from_str(json_str).map_err(|e| format!("invalid llvm-cov JSON export: {e}"))?;
    let _ = report.export_type;
    let entry = report.data.first();
    let totals = &entry.totals;

    let mut failures = Vec::new();
    let regions = PassingTrackedAxis::parse_from_raw(&totals.regions)
        .map_err(|e| failures.push(format!("regions: {e}")));
    let functions = PassingAxis::parse_from_raw(&totals.functions)
        .map_err(|e| failures.push(format!("functions: {e}")));
    let lines = PassingAxis::parse_from_raw(&totals.lines)
        .map_err(|e| failures.push(format!("lines: {e}")));
    let branches = PassingTrackedAxis::parse_from_raw(&totals.branches)
        .map_err(|e| failures.push(format!("branches: {e}")));

    let mut offending_files = Vec::new();
    for file in entry.files.as_inner() {
        let s = &file.summary;
        let missed_r = *s.regions.notcovered();
        let missed_f = s.functions.missed();
        let missed_l = s.lines.missed();
        let missed_b = *s.branches.notcovered();
        if missed_r > 0 || missed_f > 0 || missed_l > 0 || missed_b > 0 {
            offending_files.push(format!(
                "  {}: missed regions={missed_r}, functions={missed_f}, lines={missed_l}, branches={missed_b}",
                file.filename.as_inner()
            ));
        }
    }

    if offending_files.is_empty()
        && let (Ok(regions), Ok(functions), Ok(lines), Ok(branches)) =
            (regions, functions, lines, branches)
    {
        return Ok(PassingCoverageTotals { regions, functions, lines, branches });
    }

    let mut msg = if failures.is_empty() {
        String::from("coverage gate FAILED: per-file misses reported despite passing totals")
    } else {
        format!("coverage gate FAILED:\n  {}", failures.join("\n  "))
    };
    if !offending_files.is_empty() {
        msg.push_str("\noffending files:\n");
        msg.push_str(&offending_files.join("\n"));
    }
    Err(msg)
}

/// Runs `cargo llvm-cov` and enforces 100.00% coverage across all 4 axes.
///
/// Since `llvm-cov` omits functions excluded with `#[coverage(off)]`, the
/// source audit of `cargo xtask verify` runs first so exclusions fail fast.
pub fn run(repo_root: &Path, runner: &mut impl CommandRunner) -> Result<(), String> {
    crate::verify::run(repo_root)?;
    TempFileGuard::in_system_temp_pid_json(TempFilePrefix::LlvmCov)
        .and_then(|guard| run_into(repo_root, runner, &guard))
}

fn run_into(
    repo_root: &Path,
    runner: &mut impl CommandRunner,
    guard: &TempFileGuard,
) -> Result<(), String> {
    let toolchain_arg = match runner.read_env(EnvVar::VerinCoverageToolchain)? {
        Some(value) => ToolchainName::try_new(value.into_inner())
            .map(EnvArg::Toolchain)
            .map_err(|_| "invalid VERIN_COVERAGE_TOOLCHAIN".to_owned())?,
        None => EnvArg::Static(StaticEnvValue::NightlyToolchain),
    };

    runner.run_status(
        &Program::Tool(Tool::Cargo),
        &[
            "llvm-cov",
            "--all-features",
            "--branch",
            "--json",
            "--output-path",
            guard.as_str(),
            "--summary-only",
            "--workspace",
            "--",
            "--skip",
            "compile_fail_guards",
        ],
        &[(EnvVar::RustupToolchain, toolchain_arg)],
        &[],
        StdinMode::Inherit,
        Some(repo_root),
    )?;

    let json = fs::read_to_string(guard.path())
        .and_then(|json| {
            if json.is_empty() { Err(std::io::Error::other("empty report")) } else { Ok(json) }
        })
        .map_err(|e| format!("failed to read coverage report {}: {e}", guard.as_str()))?;
    let totals = parse_coverage_json(&json)?;

    println!(
        "coverage: PASS — 100.00% across all 4 axes ({} regions, {} functions, {} lines, {} branches; 0 missed)",
        totals.regions.count().as_inner(),
        totals.functions.count().as_inner(),
        totals.lines.count().as_inner(),
        totals.branches.count().as_inner(),
    );
    Ok(())
}

#[cfg(test)]
fn check_stale_report(stem: &str, passing: &str) {
    use crate::cmd::test_support::{FakeRunner, create_valid_fixture_repo};
    let dir = create_valid_fixture_repo("stale");
    let old = dir.path().join(format!("{stem}.json"));
    fs::write(&old, passing).unwrap();
    let guard = TempFileGuard::create(dir.path(), stem, ".json").unwrap();

    let mut silent = FakeRunner::default();
    assert!(run_into(dir.path(), &mut silent, &guard).unwrap_err().contains("empty report"));
    assert!(silent.status_calls[0].args.iter().any(|arg| arg == guard.as_str()));

    let mut fresh =
        FakeRunner { write_output_path: Some(passing.to_owned()), ..FakeRunner::default() };
    run_into(dir.path(), &mut fresh, &guard).unwrap();
    assert_eq!(fs::read_to_string(&old).unwrap(), passing);
}

#[cfg(test)]
mod tests {
    mod run {
        use super::super::run;
        use crate::cmd::test_support::{FakeRunner, create_valid_fixture_repo, write_file};
        use crate::cmd::{EnvVar, StdinMode};

        const PASSING_JSON: &str = r#"{
            "type": "llvm.coverage.json.export",
            "version": "3.1.0",
            "data": [{
                "files": [{
                    "filename": "crates/verin-core/src/lib.rs",
                    "summary": {
                        "regions":   { "count": 100, "covered": 100, "notcovered": 0, "percent": 100.0 },
                        "functions": { "count": 20,  "covered": 20,  "percent": 100.0 },
                        "lines":     { "count": 80,  "covered": 80,  "percent": 100.0 },
                        "branches":  { "count": 12,  "covered": 12,  "notcovered": 0, "percent": 100.0 }
                    }
                }],
                "totals": {
                    "regions":   { "count": 100, "covered": 100, "notcovered": 0, "percent": 100 },
                    "functions": { "count": 20,  "covered": 20,  "percent": 100 },
                    "lines":     { "count": 80,  "covered": 80,  "percent": 100 },
                    "branches":  { "count": 12,  "covered": 12,  "notcovered": 0, "percent": 100 }
                }
            }]
        }"#;

        fn run_with_json(json: &str) -> Result<(), String> {
            let mut runner =
                FakeRunner { write_output_path: Some(json.to_owned()), ..FakeRunner::default() };
            let repo = create_valid_fixture_repo("verin_cov_json");
            run(repo.path(), &mut runner)
        }

        #[test]
        fn rejects_coverage_off_before_running_llvm_cov() {
            for (rel, snippet) in [
                ("src/lib.rs", "#[coverage(off)]\npub fn hidden() {}\n"),
                (
                    "tests/zz_unused.rs",
                    "#![feature(coverage_attribute)]\n#[coverage(off)]\npub fn uncovered() {}\n",
                ),
            ] {
                let repo = create_valid_fixture_repo("verin_cov_off");
                write_file(repo.path(), rel, snippet);
                let mut runner = FakeRunner {
                    write_output_path: Some(PASSING_JSON.to_owned()),
                    ..FakeRunner::default()
                };
                let err = run(repo.path(), &mut runner).unwrap_err();
                assert!(err.contains(&format!("{rel}: forbidden `coverage(...)` attribute")));
                assert_eq!(runner.status_calls.len(), 0);
            }
        }

        #[test]
        fn stale_report() {
            crate::coverage::check_stale_report("report", PASSING_JSON);
        }

        #[test]
        fn invokes_llvm_cov_with_default_or_override_toolchain_and_handles_io_errors() {
            let repo = create_valid_fixture_repo("verin_cov_unit");
            let mut runner = FakeRunner {
                write_output_path: Some(PASSING_JSON.to_owned()),
                ..FakeRunner::default()
            };
            run(repo.path(), &mut runner).unwrap();
            assert_eq!(runner.status_calls.len(), 1);
            assert_eq!(runner.status_calls[0].program, "cargo");
            assert_eq!(runner.status_calls[0].args[0], "llvm-cov");
            assert_eq!(runner.status_calls[0].stdin, StdinMode::Inherit);
            assert_eq!(
                runner.status_calls[0].envs,
                vec![(EnvVar::RustupToolchain, "nightly-2026-12-09".to_owned())]
            );

            // Custom valid toolchain override.
            let mut custom = FakeRunner {
                write_output_path: Some(PASSING_JSON.to_owned()),
                ..FakeRunner::default()
            };
            custom.set_env(EnvVar::VerinCoverageToolchain, "nightly-2026-11-01");
            run(repo.path(), &mut custom).unwrap();
            assert_eq!(
                custom.status_calls[0].envs,
                vec![(EnvVar::RustupToolchain, "nightly-2026-11-01".to_owned())]
            );

            // Invalid toolchain override & env read error.
            let mut bad_tc = FakeRunner::default();
            bad_tc.set_env(EnvVar::VerinCoverageToolchain, "bad toolchain");
            assert!(run(repo.path(), &mut bad_tc).unwrap_err().contains("invalid"));

            let mut env_err = FakeRunner::default();
            env_err.set_env_err(EnvVar::VerinCoverageToolchain, "env boom");
            assert_eq!(run(repo.path(), &mut env_err).unwrap_err(), "env boom");

            // Subprocess failure & a report that was never written.
            let mut cmd_fail = FakeRunner::default();
            cmd_fail.push_status(Err("cov failed".to_owned()));
            assert_eq!(run(repo.path(), &mut cmd_fail).unwrap_err(), "cov failed");

            let mut no_file = FakeRunner::default();
            assert!(run(repo.path(), &mut no_file).unwrap_err().contains("failed to read"));
        }

        #[test]
        #[allow(clippy::too_many_lines)]
        fn rejects_every_axis_failure_inconsistency_and_offending_file_combination() {
            // Missed region, function, line, branch individually to cover all offending-file OR arms.
            let missed_r = PASSING_JSON
                .replace(
                    r#""regions":   { "count": 100, "covered": 100, "notcovered": 0, "percent": 100.0 }"#,
                    r#""regions":   { "count": 100, "covered": 99,  "notcovered": 1, "percent": 99.0 }"#,
                )
                .replace(
                    r#""regions":   { "count": 100, "covered": 100, "notcovered": 0, "percent": 100 }"#,
                    r#""regions":   { "count": 100, "covered": 99,  "notcovered": 1, "percent": 99.0 }"#,
                );
            let err_r = run_with_json(&missed_r).unwrap_err();
            assert!(err_r.contains("regions:") && err_r.contains("offending files:"));

            let missed_f = PASSING_JSON
                .replace(
                    r#""functions": { "count": 20,  "covered": 20,  "percent": 100.0 }"#,
                    r#""functions": { "count": 20,  "covered": 19,  "percent": 100.0 }"#,
                )
                .replace(
                    r#""functions": { "count": 20,  "covered": 20,  "percent": 100 }"#,
                    r#""functions": { "count": 20,  "covered": 19,  "percent": 100.0 }"#,
                );
            let err_f = run_with_json(&missed_f).unwrap_err();
            assert!(
                err_f.contains("functions:")
                    && err_f.contains("missed 1 of 20")
                    && err_f.contains("offending files:")
            );

            let missed_l = PASSING_JSON
                .replace(
                    r#""lines":     { "count": 80,  "covered": 80,  "percent": 100.0 }"#,
                    r#""lines":     { "count": 80,  "covered": 79,  "percent": 98.75 }"#,
                )
                .replace(
                    r#""lines":     { "count": 80,  "covered": 80,  "percent": 100 }"#,
                    r#""lines":     { "count": 80,  "covered": 79,  "percent": 98.75 }"#,
                );
            let err_l = run_with_json(&missed_l).unwrap_err();
            assert!(
                err_l.contains("lines:")
                    && err_l.contains("percent=98.75%")
                    && err_l.contains("offending files:")
            );

            let missed_b = PASSING_JSON
                .replace(
                    r#""branches":  { "count": 12,  "covered": 12,  "notcovered": 0, "percent": 100.0 }"#,
                    r#""branches":  { "count": 12,  "covered": 11,  "notcovered": 1, "percent": 91.67 }"#,
                )
                .replace(
                    r#""branches":  { "count": 12,  "covered": 12,  "notcovered": 0, "percent": 100 }"#,
                    r#""branches":  { "count": 12,  "covered": 11,  "notcovered": 1, "percent": 91.67 }"#,
                );
            let err_b = run_with_json(&missed_b).unwrap_err();
            assert!(err_b.contains("branches:") && err_b.contains("crates/verin-core/src/lib.rs"));

            // Synthetic contradiction: file-only misses on all 4 axes in both file positions
            // must fail even when aggregate totals claim 100.00%.
            let two_files_ok = PASSING_JSON.replace(
                r#""files": ["#,
                r#""files": [{
                    "filename": "crates/verin-core/src/a.rs",
                    "summary": {
                        "regions":   { "count": 100, "covered": 100, "notcovered": 0, "percent": 100.0 },
                        "functions": { "count": 20,  "covered": 20,  "percent": 100.0 },
                        "lines":     { "count": 80,  "covered": 80,  "percent": 100.0 },
                        "branches":  { "count": 12,  "covered": 12,  "notcovered": 0, "percent": 100.0 }
                    }
                },"#,
            );
            assert!(run_with_json(&two_files_ok).is_ok());
            for (from, to) in [
                (
                    r#""regions":   { "count": 100, "covered": 100, "notcovered": 0, "percent": 100.0 }"#,
                    r#""regions":   { "count": 100, "covered": 99,  "notcovered": 1, "percent": 99.0 }"#,
                ),
                (
                    r#""functions": { "count": 20,  "covered": 20,  "percent": 100.0 }"#,
                    r#""functions": { "count": 20,  "covered": 19,  "percent": 95.0 }"#,
                ),
                (
                    r#""lines":     { "count": 80,  "covered": 80,  "percent": 100.0 }"#,
                    r#""lines":     { "count": 80,  "covered": 79,  "percent": 98.75 }"#,
                ),
                (
                    r#""branches":  { "count": 12,  "covered": 12,  "notcovered": 0, "percent": 100.0 }"#,
                    r#""branches":  { "count": 12,  "covered": 11,  "notcovered": 1, "percent": 91.67 }"#,
                ),
            ] {
                let first_miss = two_files_ok.replacen(from, to, 1);
                let err_first = run_with_json(&first_miss).unwrap_err();
                assert!(
                    err_first.contains("per-file misses")
                        && err_first.contains("crates/verin-core/src/a.rs")
                );
                let idx = two_files_ok.rfind(from).unwrap();
                let mut second_miss = two_files_ok.clone();
                second_miss.replace_range(idx..idx + from.len(), to);
                let err_second = run_with_json(&second_miss).unwrap_err();
                assert!(
                    err_second.contains("per-file misses")
                        && err_second.contains("crates/verin-core/src/lib.rs")
                );
            }

            // Zero covered (covered=0 of N), zero total count (vacuous), and sub-100% with 0 missed.
            let zero_cov_axis = PASSING_JSON.replace(
                r#""functions": { "count": 20,  "covered": 20,  "percent": 100 }"#,
                r#""functions": { "count": 20,  "covered": 0,   "percent": 0 }"#,
            );
            assert!(run_with_json(&zero_cov_axis).unwrap_err().contains("covered=0 of 20"));

            let zero_cov_tracked = PASSING_JSON.replace(
                r#""branches":  { "count": 12,  "covered": 12,  "notcovered": 0, "percent": 100 }"#,
                r#""branches":  { "count": 12,  "covered": 0,   "notcovered": 12, "percent": 0 }"#,
            );
            assert!(run_with_json(&zero_cov_tracked).unwrap_err().contains("covered=0 of 12"));

            let vacuous_axis = PASSING_JSON.replace(
                r#""functions": { "count": 20,  "covered": 20,  "percent": 100 }"#,
                r#""functions": { "count": 0,   "covered": 0,   "percent": 0 }"#,
            );
            assert!(run_with_json(&vacuous_axis).unwrap_err().contains("vacuous total count"));

            let vacuous_tracked = PASSING_JSON.replace(
                r#""branches":  { "count": 12,  "covered": 12,  "notcovered": 0, "percent": 100 }"#,
                r#""branches":  { "count": 0,   "covered": 0,   "notcovered": 0, "percent": 0 }"#,
            );
            assert!(run_with_json(&vacuous_tracked).unwrap_err().contains("vacuous total count"));

            // Sub-100% tracked percent with 0 missed & clean files (covers !offending_files.is_empty() == false).
            let sub_pct_tracked = PASSING_JSON.replace(
                r#""branches":  { "count": 12,  "covered": 12,  "notcovered": 0, "percent": 100 }"#,
                r#""branches":  { "count": 12,  "covered": 12,  "notcovered": 0, "percent": 99.5 }"#,
            );
            let err_sub = run_with_json(&sub_pct_tracked).unwrap_err();
            assert!(err_sub.contains("percent=99.50%") && !err_sub.contains("offending files:"));

            // Immediate IEEE-754 f64 neighbors of 100.0 must be rejected on every axis (`float_roundtrip`).
            for neighbor in ["99.99999999999999", "100.00000000000001"] {
                for (needle, axis_label) in [
                    (
                        r#""regions":   { "count": 100, "covered": 100, "notcovered": 0, "percent": 100 }"#,
                        "regions",
                    ),
                    (
                        r#""functions": { "count": 20,  "covered": 20,  "percent": 100 }"#,
                        "functions",
                    ),
                    (r#""lines":     { "count": 80,  "covered": 80,  "percent": 100 }"#, "lines"),
                    (
                        r#""branches":  { "count": 12,  "covered": 12,  "notcovered": 0, "percent": 100 }"#,
                        "branches",
                    ),
                ] {
                    let mutated = PASSING_JSON
                        .replace(needle, &needle.replace("100 }", &format!("{neighbor} }}")));
                    assert!(
                        run_with_json(&mutated).is_err(),
                        "neighbor {neighbor} on axis {axis_label} must fail"
                    );
                }
            }
        }

        #[test]
        fn rejects_structural_and_model_invariant_violations() {
            let covered_gt = PASSING_JSON.replace(
                r#""functions": { "count": 20,  "covered": 20,  "percent": 100 }"#,
                r#""functions": { "count": 20,  "covered": 21,  "percent": 100 }"#,
            );
            assert!(run_with_json(&covered_gt).is_err());

            let bad_sum = PASSING_JSON.replace(
                r#""branches":  { "count": 12,  "covered": 12,  "notcovered": 0, "percent": 100 }"#,
                r#""branches":  { "count": 12,  "covered": 10,  "notcovered": 0, "percent": 100 }"#,
            );
            assert!(run_with_json(&bad_sum).is_err());

            let dup_files = PASSING_JSON.replace(
                r#""files": [{"#,
                r#""files": [{
                    "filename": "crates/verin-core/src/lib.rs",
                    "summary": {
                        "regions":   { "count": 1, "covered": 1, "notcovered": 0, "percent": 100.0 },
                        "functions": { "count": 1, "covered": 1, "percent": 100.0 },
                        "lines":     { "count": 1, "covered": 1, "percent": 100.0 },
                        "branches":  { "count": 1, "covered": 1, "notcovered": 0, "percent": 100.0 }
                    }
                }, {"#,
            );
            assert!(run_with_json(&dup_files).is_err());

            let bad_type = PASSING_JSON.replace("llvm.coverage.json.export", "other.format");
            assert!(run_with_json(&bad_type).is_err());
            assert!(run_with_json(r#"{"type":"llvm.coverage.json.export","data":[]}"#).is_err());
        }
    }
}

#[cfg(test)]
mod proptests {
    mod run {
        use proptest::prelude::*;

        use super::super::run;
        use crate::cmd::EnvVar;
        use crate::cmd::test_support::{FakeRunner, create_valid_fixture_repo, write_file};

        type Tracked = (u64, u64, u64, f64);
        type Plain = (u64, u64, f64);
        type Summary = (Tracked, Plain, Plain, Tracked);

        fn make_json(file: Summary, total: Summary) -> String {
            let (fr, ff, fl, fb) = file;
            let (tr, tf, tl, tb) = total;
            format!(
                r#"{{
                    "type": "llvm.coverage.json.export",
                    "data": [{{
                        "files": [{{
                            "filename": "crates/verin-core/src/lib.rs",
                            "summary": {{
                                "regions":   {{ "count": {}, "covered": {}, "notcovered": {}, "percent": {} }},
                                "functions": {{ "count": {}, "covered": {}, "percent": {} }},
                                "lines":     {{ "count": {}, "covered": {}, "percent": {} }},
                                "branches":  {{ "count": {}, "covered": {}, "notcovered": {}, "percent": {} }}
                            }}
                        }}],
                        "totals": {{
                            "regions":   {{ "count": {}, "covered": {}, "notcovered": {}, "percent": {} }},
                            "functions": {{ "count": {}, "covered": {}, "percent": {} }},
                            "lines":     {{ "count": {}, "covered": {}, "percent": {} }},
                            "branches":  {{ "count": {}, "covered": {}, "notcovered": {}, "percent": {} }}
                        }}
                    }}]
                }}"#,
                fr.0,
                fr.1,
                fr.2,
                fr.3,
                ff.0,
                ff.1,
                ff.2,
                fl.0,
                fl.1,
                fl.2,
                fb.0,
                fb.1,
                fb.2,
                fb.3,
                tr.0,
                tr.1,
                tr.2,
                tr.3,
                tf.0,
                tf.1,
                tf.2,
                tl.0,
                tl.1,
                tl.2,
                tb.0,
                tb.1,
                tb.2,
                tb.3,
            )
        }

        #[test]
        fn stale_report() {
            use proptest::test_runner::{Config, TestRunner};
            let mut runner = TestRunner::new(Config {
                cases: 12,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            });
            runner
                .run(&("[a-z]{1,10}", 1u64..=10_000), |(stem, count)| {
                    let tracked = (count, count, 0, 100.0);
                    let plain = (count, count, 100.0);
                    let sum = (tracked, plain, plain, tracked);
                    crate::coverage::check_stale_report(&stem, &make_json(sum, sum));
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
            fn enforces_100_percent_gate_and_all_failure_modes(
                regions in 2u64..=10_000u64,
                functions in 2u64..=1_000u64,
                lines in 2u64..=10_000u64,
                branches in 2u64..=1_000u64,
                toolchain in any::<crate::cmd::ToolchainName>(),
            ) {
                let r_ok = (regions, regions, 0, 100.0);
                let f_ok = (functions, functions, 100.0);
                let l_ok = (lines, lines, 100.0);
                let b_ok = (branches, branches, 0, 100.0);
                let ok_sum = (r_ok, f_ok, l_ok, b_ok);

                let repo = create_valid_fixture_repo("verin_cov_prop");
                let run_json = |json: String| {
                    let mut runner =
                        FakeRunner { write_output_path: Some(json), ..FakeRunner::default() };
                    run(repo.path(), &mut runner)
                };

                // Default toolchain & custom override pass.
                let ok_json = make_json(ok_sum, ok_sum);
                prop_assert!(run_json(ok_json.clone()).is_ok());

                // Immediate f64 neighbors of 100.0 must be rejected (`serde_json/float_roundtrip`).
                for neighbor in [99.999_999_999_999_99_f64, 100.000_000_000_000_01_f64] {
                    let bad_r = ((regions, regions, 0, neighbor), f_ok, l_ok, b_ok);
                    let bad_f = (r_ok, (functions, functions, neighbor), l_ok, b_ok);
                    let bad_l = (r_ok, f_ok, (lines, lines, neighbor), b_ok);
                    let bad_b = (r_ok, f_ok, l_ok, (branches, branches, 0, neighbor));
                    for sum in [bad_r, bad_f, bad_l, bad_b] {
                        prop_assert!(run_json(make_json(ok_sum, sum)).is_err());
                    }
                }

                let mut custom = FakeRunner {
                    write_output_path: Some(ok_json),
                    ..FakeRunner::default()
                };
                custom.set_env(EnvVar::VerinCoverageToolchain, toolchain.as_inner());
                prop_assert!(run(repo.path(), &mut custom).is_ok());

                // Env / toolchain / spawn / missing-file errors.
                let mut bad_tc = FakeRunner::default();
                bad_tc.set_env(EnvVar::VerinCoverageToolchain, "bad tc");
                prop_assert!(run(repo.path(), &mut bad_tc).is_err());

                let mut env_err = FakeRunner::default();
                env_err.set_env_err(EnvVar::VerinCoverageToolchain, "err");
                prop_assert!(run(repo.path(), &mut env_err).is_err());

                let mut cmd_err = FakeRunner::default();
                cmd_err.push_status(Err("cmd".to_owned()));
                prop_assert!(run(repo.path(), &mut cmd_err).is_err());

                let mut no_file = FakeRunner::default();
                prop_assert!(run(repo.path(), &mut no_file).is_err());

                // Missed items on each of the 4 axes.
                let r_bad = (regions, regions - 1, 1, 99.0);
                let r_sum = (r_bad, f_ok, l_ok, b_ok);
                let err_r = run_json(make_json(r_sum, r_sum)).unwrap_err();
                prop_assert!(err_r.contains("regions:") && err_r.contains("offending files:"));
                let f_bad = (functions, functions - 1, 100.0);
                let f_sum = (r_ok, f_bad, l_ok, b_ok);
                let err_f = run_json(make_json(f_sum, f_sum)).unwrap_err();
                prop_assert!(err_f.contains("functions:") && err_f.contains("offending files:"));
                let l_bad = (lines, lines - 1, 99.0);
                let l_sum = (r_ok, f_ok, l_bad, b_ok);
                let err_l = run_json(make_json(l_sum, l_sum)).unwrap_err();
                prop_assert!(err_l.contains("lines:") && err_l.contains("offending files:"));
                let b_bad = (branches, branches - 1, 1, 99.0);
                let b_sum = (r_ok, f_ok, l_ok, b_bad);
                let err_b = run_json(make_json(b_sum, b_sum)).unwrap_err();
                prop_assert!(err_b.contains("branches:") && err_b.contains("offending files:"));

                // File-only misses with passing totals must be rejected on every axis.
                for bad_file_sum in [r_sum, f_sum, l_sum, b_sum] {
                    let err = run_json(make_json(bad_file_sum, ok_sum)).unwrap_err();
                    prop_assert!(err.contains("per-file misses") && err.contains("offending files:"));
                }

                // Zero covered, vacuous 0 total, and sub-100% with 0 missed.
                prop_assert!(run_json(make_json(ok_sum, (r_ok, (functions, 0, 0.0), l_ok, b_ok))).is_err());
                prop_assert!(run_json(make_json(ok_sum, (r_ok, f_ok, l_ok, (branches, 0, branches, 0.0)))).is_err());
                prop_assert!(run_json(make_json(ok_sum, (r_ok, (0, 0, 0.0), l_ok, b_ok))).is_err());
                prop_assert!(run_json(make_json(ok_sum, (r_ok, f_ok, l_ok, (0, 0, 0, 0.0)))).is_err());
                let err_sub = run_json(make_json(ok_sum, (r_ok, f_ok, l_ok, (branches, branches, 0, 99.5)))).unwrap_err();
                prop_assert!(!err_sub.contains("offending files:"));

                // Model invariant & JSON errors.
                prop_assert!(run_json(make_json(ok_sum, (r_ok, (functions, functions + 1, 100.0), l_ok, b_ok))).is_err());
                prop_assert!(run_json(make_json(ok_sum, (r_ok, f_ok, l_ok, (branches, branches - 1, 0, 100.0)))).is_err());
                let bad_json = "not-json".to_owned();
                prop_assert!(run_json(bad_json).is_err());

                // A passing report cannot hide a `#[coverage(off)]` exclusion.
                let excluded = format!("#[coverage(off)] pub fn f{lines}() {{}}\n");
                write_file(repo.path(), "src/excluded.rs", &excluded);
                let err_off = run_json(make_json(ok_sum, ok_sum)).unwrap_err();
                prop_assert!(err_off.contains("src/excluded.rs: forbidden `coverage(...)`"));
            }
        }
    }
}
