//! Self-hosted `plan.yaml` DAG integrity gate with optional local `dag-chart`
//! cross-validation.
//!
//! Enforces parity with `dag-chart validate --require-evidence`:
//! 1. Valid single-document YAML mapping with string-only keys and no
//!    `BadValue`/unresolved alias nodes, plus a non-empty `tasks` sequence.
//! 2. Optional top-level `baseline: { id: <non-blank> }` disjoint from task IDs.
//! 3. Unique non-blank task IDs and non-blank titles; exact `dag-chart` byte
//!    limits (`title <= 256`, `description <= 4096`, `assignee <= 512`), and
//!    string type checks on optional string fields.
//! 4. Known task status (`pending`, `active`, `completed`, `error`).
//! 5. `depends_on` and `baseline_gates` (when present, must be sequences—not
//!    `null`) contain unique non-blank strings referencing known task IDs or the
//!    declared `baseline.id` (with `"main"` first when present in `depends_on`),
//!    and the combined dependency graph is acyclic.
//! 6. Every `completed` task carries non-blank `evidence`, non-blank
//!    `evidence_waived`, or a complete `decision` record (`answer`,
//!    `decision_maker`, and `evidence` all non-blank strings, with no `"<<"`).
//! 7. When `dag-chart` is available locally on `PATH`, additionally invokes
//!    `dag-chart --file plan.yaml validate --require-evidence`.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::path::Path;

use yaml_rust2::yaml::Hash;
use yaml_rust2::{Yaml, YamlLoader};

use crate::cmd::{CommandRunner, Program, Tool};

/// Exact byte-length limits enforced by `dag-chart` (`FIELD_BYTE_LIMITS`).
const MAX_TITLE_BYTES: usize = 256;
const MAX_DESCRIPTION_BYTES: usize = 4096;
const MAX_ASSIGNEE_BYTES: usize = 512;

/// Optional bounded string fields validated for type and `dag-chart` byte limits.
const BOUNDED_OPTIONAL_FIELDS: &[(&str, usize)] =
    &[("description", MAX_DESCRIPTION_BYTES), ("assignee", MAX_ASSIGNEE_BYTES)];

/// Optional unbounded string fields validated for string type when non-null.
const UNBOUNDED_STRING_FIELDS: &[&str] = &[
    "evidence",
    "evidence_waived",
    "qualification_evidence",
    "git_branch",
    "git_worktree_path",
    "error",
];

#[verin::closed_set]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TaskStatus {
    #[verin(wire = "pending")]
    Pending,
    #[verin(wire = "active")]
    Active,
    #[verin(wire = "completed")]
    Completed,
    #[verin(wire = "error")]
    Error,
}

fn yaml_get<'a>(map: &'a Hash, key: &str) -> Option<&'a Yaml> {
    map.get(&Yaml::String(key.to_owned()))
}

fn check_yaml_hygiene(node: &Yaml) -> Result<(), String> {
    match node {
        Yaml::BadValue | Yaml::Alias(_) => {
            Err("plan.yaml: disallowed bad value or unresolved alias in YAML".to_owned())
        }
        Yaml::Array(items) => {
            for item in items {
                check_yaml_hygiene(item)?;
            }
            Ok(())
        }
        Yaml::Hash(map) => {
            for (key, value) in map {
                if !matches!(key, Yaml::String(_)) {
                    return Err("plan.yaml: YAML mapping keys must be strings".to_owned());
                }
                check_yaml_hygiene(value)?;
            }
            Ok(())
        }
        Yaml::Real(_) | Yaml::Integer(_) | Yaml::String(_) | Yaml::Boolean(_) | Yaml::Null => {
            Ok(())
        }
    }
}

fn parse_baseline_id(root: &Hash) -> Result<Option<String>, String> {
    let Some(raw) = yaml_get(root, "baseline") else {
        return Ok(None);
    };
    let Yaml::Hash(map) = raw else {
        return Err("plan.yaml: `baseline` must be a YAML mapping".to_owned());
    };
    let id = require_nonblank_str(map, "id", "baseline", None)?;
    Ok(Some(id))
}

fn require_nonblank_str(
    map: &Hash,
    field: &str,
    ctx: &str,
    max_bytes: Option<usize>,
) -> Result<String, String> {
    let Some(Yaml::String(val)) = yaml_get(map, field) else {
        return Err(format!("plan.yaml: {ctx} missing string `{field}`"));
    };
    if val.trim().is_empty() {
        return Err(format!("plan.yaml: {ctx} has blank `{field}`"));
    }
    if let Some(limit) = max_bytes
        && val.len() > limit
    {
        return Err(format!("plan.yaml: {ctx} `{field}` is {} bytes (max {limit})", val.len()));
    }
    Ok(val.clone())
}

fn has_nonblank_string(map: &Hash, field: &str) -> bool {
    matches!(yaml_get(map, field), Some(Yaml::String(val)) if !val.trim().is_empty())
}

fn has_complete_decision(map: &Hash) -> bool {
    let Some(Yaml::Hash(decision)) = yaml_get(map, "decision") else {
        return false;
    };
    yaml_get(decision, "<<").is_none()
        && has_nonblank_string(decision, "answer")
        && has_nonblank_string(decision, "decision_maker")
        && has_nonblank_string(decision, "evidence")
}

fn validate_optional_fields(map: &Hash, id: &str) -> Result<(), String> {
    for &(field, limit) in BOUNDED_OPTIONAL_FIELDS {
        let Some(val) = yaml_get(map, field) else {
            continue;
        };
        if matches!(val, Yaml::Null) {
            continue;
        }
        let Yaml::String(text) = val else {
            return Err(format!("plan.yaml: task `{id}` field `{field}` must be a string"));
        };
        if text.len() > limit {
            return Err(format!(
                "plan.yaml: task `{id}` field `{field}` is {} bytes (max {limit})",
                text.len()
            ));
        }
    }
    for &field in UNBOUNDED_STRING_FIELDS {
        let Some(val) = yaml_get(map, field) else {
            continue;
        };
        if matches!(val, Yaml::Null) {
            continue;
        }
        if !matches!(val, Yaml::String(_)) {
            return Err(format!("plan.yaml: task `{id}` field `{field}` must be a string"));
        }
    }
    Ok(())
}

fn parse_ref_list(map: &Hash, field: &str, id: &str) -> Result<Vec<String>, String> {
    let Some(raw) = yaml_get(map, field) else {
        return Ok(Vec::new());
    };
    let Yaml::Array(items) = raw else {
        return Err(format!("plan.yaml: task `{id}` `{field}` must be a sequence"));
    };
    let mut refs = Vec::with_capacity(items.len());
    let mut seen = BTreeSet::new();
    for item in items {
        let Yaml::String(dep) = item else {
            return Err(format!("plan.yaml: task `{id}` has non-string entry in `{field}`"));
        };
        if dep.trim().is_empty() {
            return Err(format!("plan.yaml: task `{id}` has blank `{field}` entry"));
        }
        if !seen.insert(dep.clone()) {
            return Err(format!("plan.yaml: task `{id}` has duplicate `{field}` entry `{dep}`"));
        }
        refs.push(dep.clone());
    }
    Ok(refs)
}

fn check_graph(
    baseline_id: Option<&str>,
    known_ids: &BTreeSet<String>,
    deps_by_id: &BTreeMap<String, Vec<String>>,
    gates_by_id: &BTreeMap<String, Vec<String>>,
) -> Result<(), String> {
    let mut in_degree: BTreeMap<&str, usize> =
        known_ids.iter().map(|id| (id.as_str(), 0)).collect();
    let mut dependents: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();

    for (id, deps) in deps_by_id {
        for (pos, dep) in deps.iter().enumerate() {
            if dep == "main" && pos != 0 {
                return Err(format!(
                    "plan.yaml: task `{id}` must list `main` first in `depends_on`"
                ));
            }
            if baseline_id == Some(dep.as_str()) {
                continue;
            }
            if !known_ids.contains(dep) {
                return Err(format!("plan.yaml: task `{id}` depends on unknown task `{dep}`"));
            }
            dependents.entry(dep.as_str()).or_default().insert(id.as_str());
            *in_degree.entry(id.as_str()).or_default() += 1;
        }
    }

    for (id, gates) in gates_by_id {
        for gate in gates {
            if baseline_id == Some(gate.as_str()) {
                continue;
            }
            if !known_ids.contains(gate) {
                return Err(format!(
                    "plan.yaml: task `{id}` `baseline_gates` references unknown task `{gate}`"
                ));
            }
            if dependents.entry(gate.as_str()).or_default().insert(id.as_str()) {
                *in_degree.entry(id.as_str()).or_default() += 1;
            }
        }
    }

    let mut queue: VecDeque<&str> =
        in_degree.iter().filter_map(|(&id, &deg)| (deg == 0).then_some(id)).collect();
    let mut visited = 0usize;
    while let Some(node) = queue.pop_front() {
        visited += 1;
        if let Some(next_nodes) = dependents.get(node) {
            for &next in next_nodes {
                let deg = in_degree.entry(next).or_default();
                *deg = deg.saturating_sub(1);
                if *deg == 0 {
                    queue.push_back(next);
                }
            }
        }
    }

    if visited != known_ids.len() {
        let cycle_ids: Vec<&str> =
            in_degree.iter().filter_map(|(&id, &deg)| (deg > 0).then_some(id)).collect();
        return Err(format!("plan.yaml: dependency cycle involving {}", cycle_ids.join(", ")));
    }
    Ok(())
}

/// Validates `plan.yaml` syntax, schema bounds, dependencies, acyclicity, and
/// completed-task evidence using the self-hosted YAML checker.
pub fn verify_plan_yaml(repo_root: &Path) -> Result<usize, String> {
    let path = repo_root.join("plan.yaml");
    let src =
        fs::read_to_string(&path).map_err(|e| format!("failed to read {}: {e}", path.display()))?;
    let docs =
        YamlLoader::load_from_str(&src).map_err(|e| format!("plan.yaml: invalid YAML: {e}"))?;
    let [root_doc @ Yaml::Hash(root)] = docs.as_slice() else {
        return Err("plan.yaml: expected a single YAML mapping document".to_owned());
    };
    check_yaml_hygiene(root_doc)?;
    let baseline_id = parse_baseline_id(root)?;
    let Some(Yaml::Array(tasks)) = yaml_get(root, "tasks") else {
        return Err("plan.yaml: missing or invalid `tasks` sequence".to_owned());
    };
    if tasks.is_empty() {
        return Err("plan.yaml: `tasks` must not be empty".to_owned());
    }

    let mut known_ids = BTreeSet::new();
    let mut deps_by_id = BTreeMap::new();
    let mut gates_by_id = BTreeMap::new();

    for (idx, entry) in tasks.iter().enumerate() {
        let Yaml::Hash(map) = entry else {
            return Err(format!("plan.yaml: task #{idx} must be a YAML mapping"));
        };
        let idx_ctx = format!("task #{idx}");
        let id = require_nonblank_str(map, "id", &idx_ctx, None)?;
        if baseline_id.as_deref() == Some(id.as_str()) {
            return Err(format!("plan.yaml: task id `{id}` conflicts with baseline id"));
        }
        if !known_ids.insert(id.clone()) {
            return Err(format!("plan.yaml: duplicate task id `{id}`"));
        }
        let task_ctx = format!("task `{id}`");
        let _title = require_nonblank_str(map, "title", &task_ctx, Some(MAX_TITLE_BYTES))?;
        let Some(Yaml::String(raw_status)) = yaml_get(map, "status") else {
            return Err(format!("plan.yaml: task `{id}` missing string `status`"));
        };
        let status = TaskStatus::parse(raw_status)
            .map_err(|_| format!("plan.yaml: task `{id}` has invalid status `{raw_status}`"))?;
        validate_optional_fields(map, &id)?;
        if status == TaskStatus::Completed
            && !has_nonblank_string(map, "evidence")
            && !has_nonblank_string(map, "evidence_waived")
            && !has_complete_decision(map)
        {
            return Err(format!(
                "plan.yaml: completed task `{id}` is missing non-blank `evidence`, `evidence_waived`, or complete `decision`"
            ));
        }
        let deps = parse_ref_list(map, "depends_on", &id)?;
        let gates = parse_ref_list(map, "baseline_gates", &id)?;
        deps_by_id.insert(id.clone(), deps);
        gates_by_id.insert(id, gates);
    }

    check_graph(baseline_id.as_deref(), &known_ids, &deps_by_id, &gates_by_id)?;
    Ok(known_ids.len())
}

fn has_dag_chart_cli(runner: &mut impl CommandRunner) -> bool {
    runner
        .run_output(&Program::Tool(Tool::DagChart), &["--version"], &[], None)
        .is_ok_and(|out| out.success)
}

/// Validates `plan.yaml` via the self-hosted checker and additionally runs
/// `dag-chart --file plan.yaml validate --require-evidence` when installed.
pub fn run(repo_root: &Path, runner: &mut impl CommandRunner) -> Result<(), String> {
    let count = verify_plan_yaml(repo_root)?;
    if has_dag_chart_cli(runner) {
        let out = runner
            .run_output(
                &Program::Tool(Tool::DagChart),
                &["--file", "plan.yaml", "validate", "--require-evidence"],
                &[],
                Some(repo_root),
            )
            .map_err(|e| format!("failed to run `dag-chart validate`: {e}"))?;
        if !out.success {
            let detail =
                if out.stderr.trim().is_empty() { out.stdout.trim() } else { out.stderr.trim() };
            return Err(format!("`dag-chart validate` failed: {detail}"));
        }
        println!("plan-check: validated {count} tasks in plan.yaml (+ dag-chart validate)");
    } else {
        println!("plan-check: validated {count} tasks in plan.yaml");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    mod verify_plan_yaml {
        use std::fs;
        use std::path::Path;

        use super::super::{
            MAX_ASSIGNEE_BYTES, MAX_DESCRIPTION_BYTES, MAX_TITLE_BYTES, verify_plan_yaml,
        };
        use crate::cmd::{TempDirGuard, TempEntryName};

        fn temp_repo(tag: &str) -> TempDirGuard {
            let name =
                TempEntryName::try_new(format!("verin_pc_{tag}_{}", std::process::id())).unwrap();
            TempDirGuard::create_under(&std::env::temp_dir(), &name).unwrap()
        }

        #[test]
        fn validates_clean_plan_with_baseline_decisions_gates_and_evidence() {
            let dir = temp_repo("ok");
            let yaml = concat!(
                "baseline:\n",
                "  id: main\n",
                "meta:\n",
                "  flag: true\n",
                "  count: 3\n",
                "  ratio: 1.5\n",
                "tasks:\n",
                "- id: T-1\n",
                "  title: First\n",
                "  description: null\n",
                "  evidence: Verified\n",
                "  error: null\n",
                "  status: completed\n",
                "- id: T-2\n",
                "  title: Second\n",
                "  description: Valid description\n",
                "  assignee: https://github.com/dkubb\n",
                "  status: completed\n",
                "  evidence_waived: Historic waiver\n",
                "  depends_on:\n",
                "  - main\n",
                "  - T-1\n",
                "  baseline_gates:\n",
                "  - main\n",
                "  - T-1\n",
                "- id: T-3\n",
                "  title: Decision task\n",
                "  status: completed\n",
                "  decision:\n",
                "    answer: Approved\n",
                "    decision_maker: Dan\n",
                "    evidence: Recorded in PR\n",
                "  depends_on:\n",
                "  - T-1\n",
                "  - T-2\n",
                "- id: T-4\n",
                "  title: Active\n",
                "  status: active\n",
                "  baseline_gates:\n",
                "  - T-2\n",
                "- id: T-5\n",
                "  title: Failed\n",
                "  status: error\n",
                "  error: boom\n",
            );
            fs::write(dir.path().join("plan.yaml"), yaml).unwrap();
            assert_eq!(verify_plan_yaml(dir.path()), Ok(5));
        }

        fn assert_rejects(tag: &str, cases: &[(&str, &str)]) {
            let dir = temp_repo(tag);
            for (yaml, expected) in cases {
                fs::write(dir.path().join("plan.yaml"), yaml).unwrap();
                let err = verify_plan_yaml(dir.path()).unwrap_err();
                assert!(err.contains(expected), "expected `{expected}` in `{err}` for:\n{yaml}");
            }
        }

        #[test]
        fn rejects_malformed_yaml_baseline_and_field_violations() {
            assert!(verify_plan_yaml(Path::new("/nonexistent/verin-pc-missing")).is_err());

            let over_title = "t".repeat(MAX_TITLE_BYTES + 1);
            let over_desc = "d".repeat(MAX_DESCRIPTION_BYTES + 1);
            let over_assignee = "a".repeat(MAX_ASSIGNEE_BYTES + 1);
            assert_rejects(
                "bad_fields",
                &[
                    (":\n  - [unclosed", "invalid YAML"),
                    (
                        "tasks:\n- id: A\n  title: X\n  title: Y\n  status: pending\n",
                        "invalid YAML",
                    ),
                    ("- not-a-mapping\n", "single YAML mapping"),
                    ("tasks: []\n---\ntasks: []\n", "single YAML mapping"),
                    (
                        "123: bad\ntasks:\n- id: A\n  title: X\n  status: pending\n",
                        "keys must be strings",
                    ),
                    (
                        "extra: &a [*a]\ntasks:\n- id: A\n  title: X\n  status: pending\n",
                        "disallowed bad value",
                    ),
                    (
                        "extra: !!int nope\ntasks:\n- id: A\n  title: X\n  status: pending\n",
                        "disallowed bad value",
                    ),
                    (
                        "baseline: 42\ntasks:\n- id: A\n  title: X\n  status: pending\n",
                        "`baseline` must be a YAML mapping",
                    ),
                    (
                        "baseline:\n  id: ' '\ntasks:\n- id: A\n  title: X\n  status: pending\n",
                        "baseline has blank `id`",
                    ),
                    (
                        "baseline:\n  id: A\ntasks:\n- id: A\n  title: X\n  status: pending\n",
                        "conflicts with baseline id",
                    ),
                    ("other: 1\n", "missing or invalid `tasks`"),
                    ("tasks: 42\n", "missing or invalid `tasks`"),
                    ("tasks: []\n", "must not be empty"),
                    ("tasks:\n- 123\n", "must be a YAML mapping"),
                    ("tasks:\n- title: A\n  status: pending\n", "missing string `id`"),
                    ("tasks:\n- id: '   '\n  title: A\n  status: pending\n", "blank `id`"),
                    (
                        "tasks:\n- id: A\n  title: X\n  status: pending\n- id: A\n  title: Y\n  status: pending\n",
                        "duplicate task id `A`",
                    ),
                    ("tasks:\n- id: A\n  status: pending\n", "missing string `title`"),
                    ("tasks:\n- id: A\n  title: ''\n  status: pending\n", "blank `title`"),
                    (
                        &format!("tasks:\n- id: A\n  title: {over_title}\n  status: pending\n"),
                        "257 bytes (max 256)",
                    ),
                    ("tasks:\n- id: A\n  title: X\n", "missing string `status`"),
                    ("tasks:\n- id: A\n  title: X\n  status: bogus\n", "invalid status `bogus`"),
                    (
                        "tasks:\n- id: A\n  title: X\n  status: pending\n  description: 123\n",
                        "field `description` must be a string",
                    ),
                    (
                        &format!(
                            "tasks:\n- id: A\n  title: X\n  status: pending\n  description: {over_desc}\n"
                        ),
                        "field `description` is 4097 bytes (max 4096)",
                    ),
                    (
                        &format!(
                            "tasks:\n- id: A\n  title: X\n  status: pending\n  assignee: {over_assignee}\n"
                        ),
                        "field `assignee` is 513 bytes (max 512)",
                    ),
                    (
                        "tasks:\n- id: A\n  title: X\n  status: pending\n  evidence: 123\n",
                        "field `evidence` must be a string",
                    ),
                ],
            );
        }

        #[test]
        fn rejects_missing_evidence_and_dependency_graph_violations() {
            assert_rejects(
                "bad_graph",
                &[
                    (
                        "tasks:\n- id: A\n  title: X\n  status: completed\n",
                        "missing non-blank `evidence`",
                    ),
                    (
                        "tasks:\n- id: A\n  title: X\n  status: completed\n  evidence: '  '\n  evidence_waived: ''\n  decision:\n    <<: {}\n    answer: Yes\n    decision_maker: Dan\n    evidence: ok\n",
                        "missing non-blank `evidence`",
                    ),
                    (
                        "tasks:\n- id: A\n  title: X\n  status: completed\n  decision:\n    answer: Yes\n    decision_maker: ' '\n    evidence: ok\n",
                        "missing non-blank `evidence`",
                    ),
                    (
                        "tasks:\n- id: A\n  title: X\n  status: completed\n  decision:\n    answer: ''\n    decision_maker: Dan\n    evidence: ok\n",
                        "missing non-blank `evidence`",
                    ),
                    (
                        "tasks:\n- id: A\n  title: X\n  status: completed\n  decision:\n    answer: Yes\n    decision_maker: Dan\n    evidence: ''\n",
                        "missing non-blank `evidence`",
                    ),
                    (
                        "tasks:\n- id: A\n  title: X\n  status: pending\n  depends_on: null\n",
                        "`depends_on` must be a sequence",
                    ),
                    (
                        "tasks:\n- id: A\n  title: X\n  status: pending\n  depends_on: bad\n",
                        "`depends_on` must be a sequence",
                    ),
                    (
                        "tasks:\n- id: A\n  title: X\n  status: pending\n  depends_on:\n  - 7\n",
                        "non-string entry in `depends_on`",
                    ),
                    (
                        "tasks:\n- id: A\n  title: X\n  status: pending\n  depends_on:\n  - '  '\n",
                        "blank `depends_on` entry",
                    ),
                    (
                        "tasks:\n- id: A\n  title: X\n  status: pending\n  depends_on:\n  - A\n  - A\n",
                        "duplicate `depends_on` entry `A`",
                    ),
                    (
                        "tasks:\n- id: A\n  title: X\n  status: pending\n  depends_on:\n  - main\n",
                        "unknown task `main`",
                    ),
                    (
                        "baseline:\n  id: main\ntasks:\n- id: A\n  title: X\n  status: pending\n- id: B\n  title: Y\n  status: pending\n  depends_on:\n  - A\n  - main\n",
                        "must list `main` first",
                    ),
                    (
                        "tasks:\n- id: A\n  title: X\n  status: pending\n  depends_on:\n  - MISSING\n",
                        "unknown task `MISSING`",
                    ),
                    (
                        "tasks:\n- id: A\n  title: X\n  status: pending\n  baseline_gates:\n  - MISSING\n",
                        "`baseline_gates` references unknown task `MISSING`",
                    ),
                    (
                        "tasks:\n- id: main\n  title: Main task\n  status: pending\n  depends_on:\n  - main\n",
                        "dependency cycle involving main",
                    ),
                    (
                        "tasks:\n- id: A\n  title: X\n  status: pending\n  depends_on:\n  - B\n- id: B\n  title: Y\n  status: pending\n  baseline_gates:\n  - A\n",
                        "dependency cycle involving A, B",
                    ),
                ],
            );
        }
    }

    mod run {
        use super::super::run;
        use crate::cmd::CommandOutput;
        use crate::cmd::test_support::{FakeRunner, create_valid_fixture_repo};

        #[test]
        fn runs_self_hosted_check_and_optional_dag_chart_validation() {
            let repo = create_valid_fixture_repo("verin_pc_run");

            // Absent dag-chart: self-hosted check alone succeeds.
            let mut absent = FakeRunner::default();
            absent.push_output(Err("not found".to_owned()));
            run(repo.path(), &mut absent).unwrap();
            assert_eq!(absent.output_calls.len(), 1);
            assert_eq!(absent.output_calls[0].program, "dag-chart");

            // Present dag-chart: runs validate --require-evidence and succeeds.
            let mut present = FakeRunner::default();
            present.push_output(Ok(CommandOutput {
                success: true,
                stdout: "dag-chart 0.1.0".to_owned(),
                stderr: String::new(),
            }));
            present.push_output(Ok(CommandOutput {
                success: true,
                stdout: "{\"valid\":true}".to_owned(),
                stderr: String::new(),
            }));
            run(repo.path(), &mut present).unwrap();
            assert_eq!(present.output_calls.len(), 2);
            assert_eq!(
                present.output_calls[1].args,
                ["--file", "plan.yaml", "validate", "--require-evidence"]
            );

            // Propagates dag-chart spawn error, stderr failure, and stdout-only failure.
            let mut spawn_err = FakeRunner::default();
            spawn_err.push_output(Ok(CommandOutput {
                success: true,
                stdout: String::new(),
                stderr: String::new(),
            }));
            spawn_err.push_output(Err("boom".to_owned()));
            assert!(run(repo.path(), &mut spawn_err).unwrap_err().contains("boom"));

            let mut fail_stderr = FakeRunner::default();
            fail_stderr.push_output(Ok(CommandOutput {
                success: true,
                stdout: String::new(),
                stderr: String::new(),
            }));
            fail_stderr.push_output(Ok(CommandOutput {
                success: false,
                stdout: String::new(),
                stderr: "bad evidence".to_owned(),
            }));
            assert!(run(repo.path(), &mut fail_stderr).unwrap_err().contains("bad evidence"));

            let mut fail_stdout = FakeRunner::default();
            fail_stdout.push_output(Ok(CommandOutput {
                success: true,
                stdout: String::new(),
                stderr: String::new(),
            }));
            fail_stdout.push_output(Ok(CommandOutput {
                success: false,
                stdout: "stdout fail".to_owned(),
                stderr: String::new(),
            }));
            assert!(run(repo.path(), &mut fail_stdout).unwrap_err().contains("stdout fail"));
        }
    }
}

#[cfg(test)]
mod proptests {
    mod verify_plan_yaml {
        use std::fmt::Write as _;
        use std::fs;

        use proptest::prelude::*;

        use super::super::{MAX_DESCRIPTION_BYTES, verify_plan_yaml};
        use crate::cmd::{TempDirGuard, TempEntryName};

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 16,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn accepts_acyclic_chains_and_rejects_cycles_or_oversized_fields(
                count in 2usize..=6usize,
                id_seed in 0u32..100_000u32,
                extra_bytes in 1usize..=64usize,
            ) {
                let name = TempEntryName::try_new(format!(
                    "verin_pc_prop_{}_{id_seed}",
                    std::process::id()
                ))
                .unwrap();
                let dir = TempDirGuard::create_under(&std::env::temp_dir(), &name).unwrap();

                let mut valid = String::from("tasks:\n");
                for i in 0..count {
                    let _ = writeln!(valid, "- id: T-{i}");
                    let _ = writeln!(valid, "  title: Task {i}");
                    let _ = writeln!(valid, "  status: completed");
                    let _ = writeln!(valid, "  evidence: Ev {i}");
                    if i > 0 {
                        let _ = writeln!(valid, "  depends_on:");
                        let _ = writeln!(valid, "  - T-{}", i - 1);
                    }
                }
                fs::write(dir.path().join("plan.yaml"), &valid).unwrap();
                prop_assert_eq!(verify_plan_yaml(dir.path()), Ok(count));

                // Closing the chain into a cycle must always be rejected.
                let cyclic = valid.replacen(
                    "  evidence: Ev 0\n",
                    &format!("  evidence: Ev 0\n  depends_on:\n  - T-{}\n", count - 1),
                    1,
                );
                fs::write(dir.path().join("plan.yaml"), cyclic).unwrap();
                prop_assert!(
                    verify_plan_yaml(dir.path()).unwrap_err().contains("dependency cycle")
                );

                // Exceeding the 4096-byte description limit must always be rejected.
                let oversized = format!(
                    "tasks:\n- id: T-0\n  title: Ok\n  status: pending\n  description: {}\n",
                    "x".repeat(MAX_DESCRIPTION_BYTES + extra_bytes)
                );
                fs::write(dir.path().join("plan.yaml"), oversized).unwrap();
                prop_assert!(verify_plan_yaml(dir.path()).unwrap_err().contains("bytes"));
            }
        }
    }

    mod run {
        use proptest::prelude::*;

        use super::super::run;
        use crate::cmd::CommandOutput;
        use crate::cmd::test_support::{FakeRunner, create_valid_fixture_repo};

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 8,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn runs_with_or_without_local_dag_chart_cli(has_cli in any::<bool>()) {
                let repo = create_valid_fixture_repo("verin_pc_run_prop");
                let mut r = FakeRunner::default();
                r.push_output(Ok(CommandOutput {
                    success: has_cli,
                    stdout: String::new(),
                    stderr: String::new(),
                }));
                if has_cli {
                    r.push_output(Ok(CommandOutput {
                        success: true,
                        stdout: String::new(),
                        stderr: String::new(),
                    }));
                }
                prop_assert_eq!(run(repo.path(), &mut r), Ok(()));
                prop_assert_eq!(r.output_calls.len(), if has_cli { 2 } else { 1 });
            }
        }
    }
}
