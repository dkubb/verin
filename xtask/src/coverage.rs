//! Fail-closed 4-axis (regions, functions, lines, branches) 100.00% coverage gate.
//!
//! Invokes `cargo llvm-cov --branch --json --summary-only --output-path ...`
//! and parses the LLVM JSON export directly into `verin` domain types and models.

use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::cmd::{
    EnvValue, EnvVar, Program, StdinMode, TempEntryName, TempFileGuard, Tool, ToolchainName,
    read_env_value, run_status,
};

const DEFAULT_COVERAGE_TOOLCHAIN: &str = "nightly-2026-12-09";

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
    Self::covered_within_count
)]
#[derive(Debug, Clone, Copy, PartialEq)]
struct RawAxis {
    count: u64,
    covered: u64,
    percent: CoveragePercent,
}

impl RawAxis {
    fn covered_within_count(&self) -> bool {
        self.covered <= self.count
    }

    fn missed(&self) -> u64 {
        self.count - self.covered
    }
}

#[verin::model]
#[verin::check(
    InconsistentCounts,
    "covered + notcovered must equal total count",
    Self::counts_consistent
)]
#[derive(Debug, Clone, Copy, PartialEq)]
struct RawTrackedAxis {
    count: u64,
    covered: u64,
    notcovered: u64,
    percent: CoveragePercent,
}

impl RawTrackedAxis {
    fn counts_consistent(&self) -> bool {
        self.covered.checked_add(self.notcovered) == Some(self.count)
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

#[verin::domain(len(1..=1024), distinct_by(RawFileSummary::filename))]
#[derive(Debug, Clone)]
struct InstrumentedFiles(Vec<RawFileSummary>);

#[derive(Debug, Clone, Deserialize, Serialize, verin::Value)]
struct RawExportData {
    files: InstrumentedFiles,
    totals: RawSummary,
}

#[verin::domain(len(1..=1))]
#[derive(Debug, Clone)]
struct SingleExportData(Vec<RawExportData>);

#[derive(Debug, Clone, Deserialize)]
struct RawCoverageReport {
    #[serde(rename = "type")]
    export_type: LlvmExportType,
    data: SingleExportData,
}

#[verin::model]
#[verin::check(MissedItems, "covered count must equal total count", Self::is_complete)]
#[derive(Debug, Clone, Copy, PartialEq)]
struct PassingAxis {
    count: NonZeroCount,
    covered: NonZeroCount,
    percent: FullPercent,
}

impl PassingAxis {
    fn is_complete(&self) -> bool {
        *self.covered.as_inner() == *self.count.as_inner()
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

#[verin::model]
#[verin::check(MissedItems, "covered count must equal total count", Self::is_complete)]
#[derive(Debug, Clone, Copy, PartialEq)]
struct PassingTrackedAxis {
    count: NonZeroCount,
    covered: NonZeroCount,
    notcovered: ZeroMissed,
    percent: FullPercent,
}

impl PassingTrackedAxis {
    fn is_complete(&self) -> bool {
        *self.covered.as_inner() == *self.count.as_inner()
    }

    fn parse_from_raw(raw: &RawTrackedAxis) -> Result<Self, String> {
        let total = *raw.count();
        let cov = *raw.covered();
        let missed = *raw.notcovered();
        let pct = *raw.percent().as_inner();
        let count = NonZeroCount::try_new(total)
            .map_err(|e| format!("vacuous total count ({total}): {e}"))?;
        let covered =
            NonZeroCount::try_new(cov).map_err(|e| format!("covered={cov} of {total}: {e}"))?;
        let notcovered =
            ZeroMissed::try_new(missed).map_err(|e| format!("missed={missed} of {total}: {e}"))?;
        let percent = FullPercent::try_new(pct).map_err(|e| format!("percent={pct:.2}%: {e}"))?;
        Self::try_new(count, covered, notcovered, percent)
            .map_err(|e| format!("missed {missed} of {total} ({pct:.2}%): {e}"))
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

    if let (Ok(regions), Ok(functions), Ok(lines), Ok(branches)) =
        (regions, functions, lines, branches)
    {
        return Ok(PassingCoverageTotals { regions, functions, lines, branches });
    }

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

    let mut msg = format!("coverage gate FAILED:\n  {}", failures.join("\n  "));
    if !offending_files.is_empty() {
        msg.push_str("\noffending files:\n");
        msg.push_str(&offending_files.join("\n"));
    }
    Err(msg)
}

/// Runs `cargo llvm-cov` and enforces 100.00% coverage across all 4 axes.
pub fn run(repo_root: &Path) -> Result<(), String> {
    let raw_toolchain = match read_env_value(EnvVar::VerinCoverageToolchain)? {
        Some(value) => value.into_inner(),
        None => DEFAULT_COVERAGE_TOOLCHAIN.to_owned(),
    };
    let toolchain = ToolchainName::try_new(raw_toolchain)
        .map_err(|e| format!("invalid VERIN_COVERAGE_TOOLCHAIN: {e}"))?;
    let toolchain_env = EnvValue::try_new(toolchain.into_inner())
        .map_err(|e| format!("invalid RUSTUP_TOOLCHAIN env value: {e}"))?;

    let tmp_name = TempEntryName::try_new(format!("verin-llvm-cov-{}.json", std::process::id()))
        .map_err(|e| format!("invalid coverage temp filename: {e}"))?;
    let guard = TempFileGuard::in_system_temp(&tmp_name);
    let output_path = guard.path().display().to_string();

    run_status(
        &Program::Tool(Tool::Cargo),
        &[
            "llvm-cov",
            "--all-features",
            "--branch",
            "--json",
            "--output-path",
            &output_path,
            "--summary-only",
            "--workspace",
            "--",
            "--skip",
            "compile_fail_guards",
        ],
        &[(EnvVar::RustupToolchain, toolchain_env)],
        &[],
        StdinMode::Inherit,
        Some(repo_root),
    )?;

    let json = fs::read_to_string(guard.path())
        .map_err(|e| format!("failed to read coverage report {}: {e}", guard.path().display()))?;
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
mod tests {
    mod parse_coverage_json {
        use super::super::parse_coverage_json;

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

        #[test]
        fn accepts_exact_100_percent_four_axis_report() {
            let totals = parse_coverage_json(PASSING_JSON).unwrap();
            assert_eq!(*totals.regions.count().as_inner(), 100);
            assert_eq!(*totals.functions.count().as_inner(), 20);
            assert_eq!(*totals.lines.count().as_inner(), 80);
            assert_eq!(*totals.branches.count().as_inner(), 12);
        }

        #[test]
        fn rejects_missed_branch_and_names_offending_file() {
            let missed = PASSING_JSON
                .replace(
                    r#""branches":  { "count": 12,  "covered": 12,  "notcovered": 0, "percent": 100.0 }"#,
                    r#""branches":  { "count": 12,  "covered": 11,  "notcovered": 1, "percent": 91.67 }"#,
                )
                .replace(
                    r#""branches":  { "count": 12,  "covered": 12,  "notcovered": 0, "percent": 100 }"#,
                    r#""branches":  { "count": 12,  "covered": 11,  "notcovered": 1, "percent": 91.67 }"#,
                );
            let err = parse_coverage_json(&missed).unwrap_err();
            assert!(err.contains("branches:"), "{err}");
            assert!(err.contains("crates/verin-core/src/lib.rs"), "{err}");
        }

        #[test]
        fn rejects_vacuous_zero_count_axis() {
            let vacuous = PASSING_JSON.replace(
                r#""branches":  { "count": 12,  "covered": 12,  "notcovered": 0, "percent": 100 }"#,
                r#""branches":  { "count": 0,   "covered": 0,   "notcovered": 0, "percent": 0 }"#,
            );
            let err = parse_coverage_json(&vacuous).unwrap_err();
            assert!(err.contains("vacuous total count"), "{err}");
        }

        #[test]
        fn rejects_inconsistent_counts_and_duplicate_files() {
            let covered_gt_count = PASSING_JSON.replace(
                r#""functions": { "count": 20,  "covered": 20,  "percent": 100 }"#,
                r#""functions": { "count": 20,  "covered": 21,  "percent": 100 }"#,
            );
            assert!(parse_coverage_json(&covered_gt_count).is_err());

            let inconsistent_tracked = PASSING_JSON.replace(
                r#""branches":  { "count": 12,  "covered": 12,  "notcovered": 0, "percent": 100 }"#,
                r#""branches":  { "count": 12,  "covered": 10,  "notcovered": 0, "percent": 100 }"#,
            );
            assert!(parse_coverage_json(&inconsistent_tracked).is_err());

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
            assert!(parse_coverage_json(&dup_files).is_err());
        }

        #[test]
        fn rejects_wrong_export_type_and_empty_data() {
            let bad_type = PASSING_JSON.replace("llvm.coverage.json.export", "other.format");
            assert!(parse_coverage_json(&bad_type).is_err());

            let empty_data = r#"{"type":"llvm.coverage.json.export","data":[]}"#;
            assert!(parse_coverage_json(empty_data).is_err());
        }
    }
}

#[cfg(test)]
mod proptests {
    mod parse_coverage_json {
        use proptest::prelude::*;

        use super::super::parse_coverage_json;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn accepts_100_percent_counts_and_rejects_any_missed_branch(
                regions in 1u64..=100_000u64,
                functions in 1u64..=10_000u64,
                lines in 1u64..=100_000u64,
                branches in 1u64..=10_000u64,
                missed in 1u64..=10u64,
            ) {
                let passing = format!(
                    r#"{{
                        "type": "llvm.coverage.json.export",
                        "data": [{{
                            "files": [{{
                                "filename": "crates/verin-core/src/lib.rs",
                                "summary": {{
                                    "regions":   {{ "count": {regions}, "covered": {regions}, "notcovered": 0, "percent": 100.0 }},
                                    "functions": {{ "count": {functions}, "covered": {functions}, "percent": 100.0 }},
                                    "lines":     {{ "count": {lines}, "covered": {lines}, "percent": 100.0 }},
                                    "branches":  {{ "count": {branches}, "covered": {branches}, "notcovered": 0, "percent": 100.0 }}
                                }}
                            }}],
                            "totals": {{
                                "regions":   {{ "count": {regions}, "covered": {regions}, "notcovered": 0, "percent": 100.0 }},
                                "functions": {{ "count": {functions}, "covered": {functions}, "percent": 100.0 }},
                                "lines":     {{ "count": {lines}, "covered": {lines}, "percent": 100.0 }},
                                "branches":  {{ "count": {branches}, "covered": {branches}, "notcovered": 0, "percent": 100.0 }}
                            }}
                        }}]
                    }}"#
                );
                let parsed = parse_coverage_json(&passing).unwrap();
                prop_assert_eq!(*parsed.regions.count().as_inner(), regions);
                prop_assert_eq!(*parsed.functions.count().as_inner(), functions);
                prop_assert_eq!(*parsed.lines.count().as_inner(), lines);
                prop_assert_eq!(*parsed.branches.count().as_inner(), branches);

                let total_b = branches + missed;
                let failing = format!(
                    r#"{{
                        "type": "llvm.coverage.json.export",
                        "data": [{{
                            "files": [{{
                                "filename": "crates/verin-core/src/lib.rs",
                                "summary": {{
                                    "regions":   {{ "count": {regions}, "covered": {regions}, "notcovered": 0, "percent": 100.0 }},
                                    "functions": {{ "count": {functions}, "covered": {functions}, "percent": 100.0 }},
                                    "lines":     {{ "count": {lines}, "covered": {lines}, "percent": 100.0 }},
                                    "branches":  {{ "count": {total_b}, "covered": {branches}, "notcovered": {missed}, "percent": 50.0 }}
                                }}
                            }}],
                            "totals": {{
                                "regions":   {{ "count": {regions}, "covered": {regions}, "notcovered": 0, "percent": 100.0 }},
                                "functions": {{ "count": {functions}, "covered": {functions}, "percent": 100.0 }},
                                "lines":     {{ "count": {lines}, "covered": {lines}, "percent": 100.0 }},
                                "branches":  {{ "count": {total_b}, "covered": {branches}, "notcovered": {missed}, "percent": 50.0 }}
                            }}
                        }}]
                    }}"#
                );
                prop_assert!(parse_coverage_json(&failing).is_err());
            }
        }
    }
}
