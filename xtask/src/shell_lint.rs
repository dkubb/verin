//! Strict shell linter and formatter check for `justfile` recipes, any shell
//! scripts in `scripts/`, and GitHub Actions `run:` blocks in
//! `.github/workflows/*.yml`:
//! 1. Verifies exact strict bash flags (`bash --noprofile --norc -o errexit
//!    -o errtrace -o nounset -o pipefail`) across `justfile`, `scripts/`, and
//!    top-level `defaults.run.shell` in every GitHub Actions workflow (rejecting
//!    any weaker job-level or step-level `shell:` override via a YAML 1.2 AST).
//! 2. Uses `just --dump --dump-format json` when `just` is installed, and falls
//!    back to a fail-closed pure-Rust check on thin `justfile` dispatchers when
//!    `just` is absent (such as in CI).
//! 3. Runs `shellcheck --enable=all --severity=style --shell=bash` on every
//!    block.
//! 4. Runs `shfmt --binary-next-line --case-indent --diff --indent 4
//!    --language-dialect bash --simplify --space-redirects` on every block.

use std::fs;
use std::path::Path;

use serde_json::Value;
use walkdir::WalkDir;
use yaml_rust2::{Yaml, YamlLoader};

use crate::cmd::{Program, TempEntryName, TempFileGuard, Tool, run_output, run_stdin_tool};

const STRICT_SHELL: &[&str] = &[
    "bash",
    "--noprofile",
    "--norc",
    "-o",
    "errexit",
    "-o",
    "errtrace",
    "-o",
    "nounset",
    "-o",
    "pipefail",
];

const EXPECTED_SET_SHELL_LINE: &str = "set shell := [\"bash\", \"--noprofile\", \"--norc\", \"-o\", \"errexit\", \"-o\", \"errtrace\", \"-o\", \"nounset\", \"-o\", \"pipefail\", \"-c\"]";

#[verin::domain(non_empty)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct NonEmptyBlock(String);

fn strict_shebang() -> String {
    format!("#!/usr/bin/env -S {}", STRICT_SHELL.join(" "))
}

fn strict_workflow_shell() -> String {
    format!("{} {{0}}", STRICT_SHELL.join(" "))
}

fn has_just_cli() -> bool {
    run_output(&Program::Tool(Tool::Just), &["--version"], &[], None).is_ok_and(|out| out.success)
}

fn dump_justfile_json(path: &Path) -> Result<Value, String> {
    let path_str = path.to_string_lossy();
    let output = run_output(
        &Program::Tool(Tool::Just),
        &["--dump", "--dump-format", "json", "--justfile", path_str.as_ref()],
        &[],
        None,
    )
    .map_err(|e| format!("failed to run `just --dump`: {e}"))?;
    if !output.success {
        return Err(format!(
            "`just --dump` failed on {}: {}",
            path.display(),
            output.stderr.trim()
        ));
    }
    serde_json::from_str(&output.stdout)
        .map_err(|e| format!("failed to parse `just --dump` JSON: {e}"))
}

fn parse_set_shell_json(doc: &Value) -> Result<(Vec<String>, String, String), String> {
    let shell = doc
        .get("settings")
        .and_then(|s| s.get("shell"))
        .and_then(Value::as_object)
        .ok_or_else(|| "justfile: missing `set shell := [...]` declaration".to_owned())?;
    let command = shell
        .get("command")
        .and_then(Value::as_str)
        .ok_or_else(|| "justfile: malformed `set shell` (missing command)".to_owned())?;
    let args = shell
        .get("arguments")
        .and_then(Value::as_array)
        .ok_or_else(|| "justfile: malformed `set shell` (missing arguments)".to_owned())?;
    let mut parts = Vec::with_capacity(args.len() + 1);
    parts.push(command.to_owned());
    for arg in args {
        let s =
            arg.as_str().ok_or_else(|| "justfile: non-string token in `set shell`".to_owned())?;
        parts.push(s.to_owned());
    }
    if parts.last().map(String::as_str) != Some("-c") {
        return Err("justfile: expected `set shell` to end with `\"-c\"`".to_owned());
    }
    parts.pop();
    let expected: Vec<String> = STRICT_SHELL.iter().map(|s| (*s).to_owned()).collect();
    if parts != expected {
        return Err(format!(
            "justfile: `set shell` `{parts:?}` does not match canonical strict shell `{expected:?}`"
        ));
    }
    let joined = parts.join(" ");
    Ok((parts, format!("#!/usr/bin/env -S {joined}"), format!("{joined} {{0}}")))
}

fn parse_interpreter_spec(spec: &Value) -> Option<Vec<String>> {
    let obj = spec.as_object()?;
    let cmd = obj.get("command")?.as_str()?;
    let mut out = vec![cmd.to_owned()];
    if let Some(args) = obj.get("arguments").and_then(Value::as_array) {
        for arg in args {
            out.push(arg.as_str()?.to_owned());
        }
    }
    Some(out)
}

#[derive(Debug)]
struct RecipeBlock {
    name: String,
    body: NonEmptyBlock,
}

#[allow(clippy::too_many_lines)]
fn extract_justfile_recipes_json(
    doc: &Value,
    prefix: &str,
    strict_interp: &[String],
    expected_shebang: &str,
    errors: &mut Vec<String>,
) -> Vec<RecipeBlock> {
    let mut blocks = Vec::new();
    let default_script_interp = doc
        .get("settings")
        .and_then(|s| s.get("script_interpreter"))
        .and_then(parse_interpreter_spec);

    if let Some(recipes) = doc.get("recipes").and_then(Value::as_object) {
        let mut names: Vec<&String> = recipes.keys().collect();
        names.sort();
        for name in names {
            let recipe = &recipes[name];
            let full_name =
                if prefix.is_empty() { name.clone() } else { format!("{prefix}::{name}") };
            let label = format!("justfile::{full_name}");

            let mut is_script_attr = false;
            if let Some(attrs) = recipe.get("attributes").and_then(Value::as_array) {
                for attr in attrs {
                    if let Some(obj) = attr.as_object()
                        && let Some(script_val) = obj.get("script")
                    {
                        is_script_attr = true;
                        let effective = if script_val.is_null() {
                            default_script_interp.clone()
                        } else {
                            parse_interpreter_spec(script_val)
                        };
                        if effective.as_deref() != Some(strict_interp) {
                            errors.push(format!(
                                "[script-attr] {label}: `[script]` interpreter `{effective:?}` does not match strict `set shell` (`{strict_interp:?}`)"
                            ));
                        }
                    }
                }
            }

            let Some(body_lines) = recipe.get("body").and_then(Value::as_array) else {
                continue;
            };
            if body_lines.is_empty() {
                continue;
            }

            let is_shebang = recipe.get("shebang").and_then(Value::as_bool).unwrap_or(false);
            let mut has_interpolation = false;
            let mut raw_lines = Vec::with_capacity(body_lines.len());
            for line_val in body_lines {
                let mut rendered = String::new();
                if let Some(frags) = line_val.as_array() {
                    for frag in frags {
                        if let Some(text) = frag.as_str() {
                            rendered.push_str(text);
                        } else {
                            has_interpolation = true;
                            rendered.push_str("\"${JUST_INTERPOLATION}\"");
                        }
                    }
                }
                raw_lines.push(rendered);
            }

            if is_shebang && has_interpolation {
                errors.push(format!(
                    "[template] {label}: shebang/script recipe must not use `{{{{...}}}}` interpolation; use `[positional-arguments]` and positional parameters"
                ));
            }

            let body = if is_shebang && !is_script_attr {
                let first = raw_lines.first().map_or("", String::as_str);
                if first != expected_shebang {
                    errors.push(format!(
                        "[shebang] {label}: expected `{expected_shebang}`, found `{first}`"
                    ));
                }
                let mut text = raw_lines.join("\n");
                text.push('\n');
                text
            } else {
                let mut script_lines = Vec::with_capacity(raw_lines.len() + 1);
                script_lines.push(expected_shebang.to_owned());
                for raw in &raw_lines {
                    let cleaned = if is_script_attr {
                        raw.as_str()
                    } else {
                        raw.strip_prefix('@').or_else(|| raw.strip_prefix('-')).unwrap_or(raw)
                    };
                    script_lines.push(cleaned.to_owned());
                }
                let mut text = script_lines.join("\n");
                text.push('\n');
                text
            };

            if let Ok(block) = NonEmptyBlock::try_new(body) {
                blocks.push(RecipeBlock { name: full_name, body: block });
            }
        }
    }

    if let Some(modules) = doc.get("modules").and_then(Value::as_object) {
        let mut mod_names: Vec<&String> = modules.keys().collect();
        mod_names.sort();
        for mod_name in mod_names {
            let sub_prefix =
                if prefix.is_empty() { mod_name.clone() } else { format!("{prefix}::{mod_name}") };
            match parse_set_shell_json(&modules[mod_name]) {
                Ok((sub_interp, sub_shebang, _)) => {
                    blocks.extend(extract_justfile_recipes_json(
                        &modules[mod_name],
                        &sub_prefix,
                        &sub_interp,
                        &sub_shebang,
                        errors,
                    ));
                }
                Err(err) => {
                    errors.push(format!("[set-shell] justfile::{sub_prefix}: {err}"));
                    blocks.extend(extract_justfile_recipes_json(
                        &modules[mod_name],
                        &sub_prefix,
                        strict_interp,
                        expected_shebang,
                        errors,
                    ));
                }
            }
        }
    }

    blocks
}

fn contains_script_attr(attr_line: &str) -> Result<bool, String> {
    let Some(inner) = attr_line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) else {
        return Err("unclosed or multi-line attribute requires `just` CLI".to_owned());
    };
    let mut depth = 0_usize;
    let mut in_quotes = false;
    let mut current = String::new();
    let mut parts = Vec::new();
    for ch in inner.chars() {
        match ch {
            '"' => {
                in_quotes = !in_quotes;
                current.push(ch);
            }
            '(' if !in_quotes => {
                depth += 1;
                current.push(ch);
            }
            ')' if !in_quotes => {
                depth = depth.saturating_sub(1);
                current.push(ch);
            }
            ',' if !in_quotes && depth == 0 => {
                parts.push(std::mem::take(&mut current));
            }
            _ => current.push(ch),
        }
    }
    parts.push(current);

    for part in parts {
        let trimmed = part.trim();
        let name =
            trimmed.split(|c: char| c == '(' || c == ':' || c.is_whitespace()).next().unwrap_or("");
        if name == "script" {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Fail-closed fallback audit for thin `justfile` dispatchers when `just` is not installed.
#[allow(clippy::too_many_lines)]
fn extract_thin_justfile_recipes(
    content: &str,
    expected_shebang: &str,
    errors: &mut Vec<String>,
) -> Vec<RecipeBlock> {
    let mut blocks = Vec::new();
    let mut saw_set_shell = false;
    let mut current_recipe: Option<String> = None;
    let mut current_lines: Vec<String> = Vec::new();

    let flush = |name: &mut Option<String>, lines: &mut Vec<String>, out: &mut Vec<RecipeBlock>| {
        if let Some(recipe_name) = name.take()
            && !lines.is_empty()
        {
            let mut body = String::from(expected_shebang);
            body.push('\n');
            for line in lines.drain(..) {
                body.push_str(&line);
                body.push('\n');
            }
            if let Ok(non_empty) = NonEmptyBlock::try_new(body) {
                out.push(RecipeBlock { name: recipe_name, body: non_empty });
            }
        } else {
            lines.clear();
        }
    };

    for (idx, line) in content.lines().enumerate() {
        let line_no = idx + 1;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if line.starts_with(' ') || line.starts_with('\t') {
            if current_recipe.is_none() {
                errors.push(format!(
                    "[just-syntax] justfile: line {line_no}: unexpected indented line outside a recipe body (requires `just` CLI)"
                ));
                continue;
            }
            if trimmed.starts_with("#!") {
                errors.push(format!(
                    "[shebang] justfile: line {line_no}: shebang recipe requires `just` CLI or migration to `xtask`"
                ));
                continue;
            }
            if trimmed.contains("{{") {
                errors.push(format!(
                    "[template] justfile: line {line_no}: template interpolation requires `just` CLI or positional arguments"
                ));
                continue;
            }
            let cleaned =
                trimmed.strip_prefix('@').or_else(|| trimmed.strip_prefix('-')).unwrap_or(trimmed);
            current_lines.push(cleaned.to_owned());
            continue;
        }

        flush(&mut current_recipe, &mut current_lines, &mut blocks);

        if trimmed.starts_with('#') {
            continue;
        }
        if trimmed.ends_with('\\') {
            errors.push(format!(
                "[just-syntax] justfile: line {line_no}: line continuation requires `just` CLI"
            ));
            continue;
        }
        if trimmed == EXPECTED_SET_SHELL_LINE {
            if saw_set_shell {
                errors.push(format!(
                    "[set-shell] justfile: line {line_no}: duplicate `set shell` declaration"
                ));
            }
            saw_set_shell = true;
            continue;
        }
        if trimmed.starts_with('[') {
            match contains_script_attr(trimmed) {
                Ok(true) => errors.push(format!(
                    "[script-attr] justfile: line {line_no}: `[script]` recipe requires `just` CLI or migration to `xtask`"
                )),
                Ok(false) => {}
                Err(msg) => {
                    errors.push(format!("[just-syntax] justfile: line {line_no}: {msg}"));
                }
            }
            continue;
        }
        if trimmed.starts_with("set ")
            || trimmed.starts_with("import")
            || trimmed.starts_with("mod ")
            || trimmed.starts_with("alias ")
            || trimmed.contains(":=")
        {
            errors.push(format!(
                "[just-syntax] justfile: line {line_no}: unsupported directive `{trimmed}` in thin justfile mode (requires `just` CLI)"
            ));
            continue;
        }
        if let Some((head, _)) = trimmed.split_once(':') {
            let name = head.split_whitespace().next().unwrap_or("");
            if name.is_empty()
                || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
            {
                errors.push(format!(
                    "[just-syntax] justfile: line {line_no}: invalid recipe header `{trimmed}`"
                ));
            } else {
                current_recipe = Some(name.to_owned());
            }
        } else {
            errors.push(format!(
                "[just-syntax] justfile: line {line_no}: unrecognized top-level justfile line `{trimmed}`"
            ));
        }
    }
    flush(&mut current_recipe, &mut current_lines, &mut blocks);

    if !saw_set_shell {
        errors.push(format!("[set-shell] justfile: missing exact `{EXPECTED_SET_SHELL_LINE}`"));
    }

    blocks
}

fn is_shell_shebang(first_line: &str) -> bool {
    let Some(rest) = first_line.strip_prefix("#!") else {
        return false;
    };
    let mut tokens = rest.split_whitespace();
    let Some(first) = tokens.next() else {
        return false;
    };
    let first_base = first.rsplit('/').next().unwrap_or(first);
    let interp = if first_base == "env" {
        let mut found = None;
        for tok in tokens {
            if tok.starts_with('-') || tok.contains('=') {
                continue;
            }
            found = Some(tok);
            break;
        }
        let Some(cmd) = found else {
            return false;
        };
        cmd.rsplit('/').next().unwrap_or(cmd)
    } else {
        first_base
    };
    matches!(interp, "sh" | "bash" | "dash" | "ash" | "ksh" | "mksh" | "zsh")
}

#[derive(Debug)]
struct WorkflowBlock {
    label: String,
    body: NonEmptyBlock,
}

fn yaml_get_ci<'a>(
    doc: &'a Yaml,
    key: &str,
    context: &str,
    errors: &mut Vec<String>,
) -> Option<&'a Yaml> {
    let map = doc.as_hash()?;
    let mut found: Option<&'a Yaml> = None;
    let mut count = 0_usize;
    for (k, v) in map {
        if let Some(s) = k.as_str()
            && s.eq_ignore_ascii_case(key)
        {
            count += 1;
            if found.is_none() {
                found = Some(v);
            }
        }
    }
    if count > 1 {
        errors.push(format!(
            "[workflow-yaml] {context}: duplicate case-colliding YAML key `{key}` ({count} occurrences)"
        ));
    }
    found
}

#[allow(clippy::too_many_lines)]
fn extract_workflow_runs(
    path_label: &str,
    yaml: &str,
    expected_shebang: &str,
    expected_workflow_shell: &str,
    errors: &mut Vec<String>,
) -> Vec<WorkflowBlock> {
    let mut blocks = Vec::new();
    let docs = match YamlLoader::load_from_str(yaml) {
        Ok(docs) => docs,
        Err(err) => {
            errors.push(format!("[workflow-yaml] {path_label}: failed to parse YAML: {err}"));
            return blocks;
        }
    };
    let Some(root) = docs.first() else {
        errors.push(format!("[workflow-yaml] {path_label}: empty YAML document"));
        return blocks;
    };
    if docs.len() != 1 || root.as_hash().is_none() {
        errors.push(format!(
            "[workflow-yaml] {path_label}: expected a single top-level YAML mapping"
        ));
        return blocks;
    }

    let top_shell = yaml_get_ci(root, "defaults", path_label, errors)
        .and_then(|d| yaml_get_ci(d, "run", path_label, errors))
        .and_then(|r| yaml_get_ci(r, "shell", path_label, errors));
    match top_shell.and_then(Yaml::as_str) {
        Some(val) if val == expected_workflow_shell => {}
        Some(val) => {
            errors.push(format!(
                "[workflow-shell] {path_label}: top-level `defaults.run.shell` is `{val}`, expected `{expected_workflow_shell}`"
            ));
        }
        None => {
            errors.push(format!(
                "[workflow-shell] {path_label}: missing top-level `defaults.run.shell: {expected_workflow_shell}`"
            ));
        }
    }

    let Some(jobs_yaml) = yaml_get_ci(root, "jobs", path_label, errors) else {
        return blocks;
    };
    let Some(jobs_map) = jobs_yaml.as_hash() else {
        errors.push(format!("[workflow-yaml] {path_label}: `jobs` must be a YAML mapping"));
        return blocks;
    };

    for (job_key, job_val) in jobs_map {
        let job_name = job_key.as_str().unwrap_or("unnamed-job");
        let job_ctx = format!("{path_label}::{job_name}");

        if let Some(job_shell) = yaml_get_ci(job_val, "defaults", &job_ctx, errors)
            .and_then(|d| yaml_get_ci(d, "run", &job_ctx, errors))
            .and_then(|r| yaml_get_ci(r, "shell", &job_ctx, errors))
        {
            match job_shell.as_str() {
                Some(val) if val == expected_workflow_shell => {}
                Some(val) => {
                    errors.push(format!(
                        "[workflow-shell] {job_ctx}: forbidden job shell override `{val}` (must match `{expected_workflow_shell}`)"
                    ));
                }
                None => {
                    errors.push(format!(
                        "[workflow-shell] {job_ctx}: non-string job `defaults.run.shell` override"
                    ));
                }
            }
        }

        let Some(steps_yaml) = yaml_get_ci(job_val, "steps", &job_ctx, errors) else {
            continue;
        };
        let Some(steps) = steps_yaml.as_vec() else {
            errors.push(format!("[workflow-yaml] {job_ctx}: `steps` must be a YAML sequence"));
            continue;
        };

        for (idx, step) in steps.iter().enumerate() {
            if step.as_hash().is_none() {
                errors.push(format!(
                    "[workflow-yaml] {job_ctx}: step {} must be a YAML mapping",
                    idx + 1
                ));
                continue;
            }
            let step_name = yaml_get_ci(step, "name", &job_ctx, errors)
                .and_then(Yaml::as_str)
                .map_or_else(|| format!("step-{}", idx + 1), str::to_owned);
            let label = format!("{path_label}::{step_name}");

            if let Some(step_shell) = yaml_get_ci(step, "shell", &label, errors) {
                match step_shell.as_str() {
                    Some(val) if val == expected_workflow_shell => {}
                    Some(val) => {
                        errors.push(format!(
                            "[workflow-shell] {label}: forbidden step shell override `{val}` (must match `{expected_workflow_shell}`)"
                        ));
                    }
                    None => {
                        errors.push(format!(
                            "[workflow-shell] {label}: non-string step `shell` override"
                        ));
                    }
                }
            }

            if let Some(run_yaml) = yaml_get_ci(step, "run", &label, errors) {
                match run_yaml.as_str() {
                    Some(cmd) if !cmd.trim().is_empty() => {
                        let body = format!("{expected_shebang}\n{}\n", cmd.trim_end_matches('\n'));
                        if let Ok(block) = NonEmptyBlock::try_new(body) {
                            blocks.push(WorkflowBlock { label, body: block });
                        }
                    }
                    Some(_) => {
                        errors.push(format!("[workflow-shell] {label}: empty `run:` command"));
                    }
                    None => {
                        errors.push(format!("[workflow-shell] {label}: non-string `run:` value"));
                    }
                }
            }
        }
    }

    blocks
}

fn check_script(label: &str, content: &str, errors: &mut Vec<String>) {
    if let Err(err) = run_stdin_tool(
        Tool::Shellcheck,
        &["--enable=all", "--severity=style", "--shell=bash", "-"],
        content,
    ) {
        errors.push(format!("[shellcheck] {label}:\n{err}"));
    }

    if let Err(err) = run_stdin_tool(
        Tool::Shfmt,
        &[
            "--binary-next-line",
            "--case-indent",
            "--diff",
            "--filename",
            label,
            "--indent",
            "4",
            "--language-dialect",
            "bash",
            "--simplify",
            "--space-redirects",
            "-",
        ],
        content,
    ) {
        errors.push(format!("[shfmt] {label}:\n{err}"));
    }
}

#[allow(clippy::too_many_lines)]
fn run_self_tests(
    strict_interp: &[String],
    expected_shebang: &str,
    expected_workflow_shell: &str,
    check_just_json: bool,
) -> Result<(), Vec<String>> {
    let mut failures = Vec::new();

    let valid_yaml = format!(
        "name: Test\ndefaults:\n  run:\n    shell: {expected_workflow_shell}\njobs:\n  build:\n    steps:\n      - name: LiteralPlus\n        run: |+\n          echo one\n      - name: FoldedPlain\n        run: >\n          echo\n          two\n      - name: FoldedStrip\n        run: >-\n          echo\n          three\n      - name: FoldedKeep\n        run: >+\n          echo\n          four\n      - name: ExplicitIndent\n        run: |2\n            if true; then\n              echo five\n            fi\n      - name: ActionWithShell\n        uses: example/action@deadbeef\n        with:\n          shell: sh\n"
    );
    let mut errs = Vec::new();
    let blocks = extract_workflow_runs(
        "self-test-valid.yml",
        &valid_yaml,
        expected_shebang,
        expected_workflow_shell,
        &mut errs,
    );
    if !errs.is_empty() {
        failures.push(format!("self-test `valid_yaml` failed: {errs:?}"));
    }
    if blocks.len() == 5 {
        if !blocks[0].body.as_inner().ends_with("echo one\n") {
            failures.push(format!("self-test `|+` unexpected body: {:?}", blocks[0].body));
        }
        if !blocks[1].body.as_inner().ends_with("echo two\n") {
            failures.push(format!("self-test `>` unexpected body: {:?}", blocks[1].body));
        }
        if !blocks[2].body.as_inner().ends_with("echo three\n") {
            failures.push(format!("self-test `>-` unexpected body: {:?}", blocks[2].body));
        }
        if !blocks[3].body.as_inner().ends_with("echo four\n") {
            failures.push(format!("self-test `>+` unexpected body: {:?}", blocks[3].body));
        }
        if !blocks[4].body.as_inner().contains("if true; then\n") {
            failures.push(format!("self-test `|2` unexpected body: {:?}", blocks[4].body));
        }
    } else {
        failures.push(format!(
            "self-test `block_scalars` failed: expected 5 run blocks, got {}",
            blocks.len()
        ));
    }

    let nested_only_yaml = format!(
        "name: Test\njobs:\n  build:\n    defaults:\n      run:\n        shell: {expected_workflow_shell}\n    steps:\n      - name: Run\n        run: echo ok\n"
    );
    let mut nested_errs = Vec::new();
    drop(extract_workflow_runs(
        "self-test-nested.yml",
        &nested_only_yaml,
        expected_shebang,
        expected_workflow_shell,
        &mut nested_errs,
    ));
    if !nested_errs.iter().any(|e| e.contains("missing top-level `defaults.run.shell")) {
        failures.push(format!(
            "self-test `nested_only_defaults` failed: expected missing top-level error, got {nested_errs:?}"
        ));
    }

    let adversarial_yaml = format!(
        "name: Adversarial\ndefaults:\n  run:\n    shell: {expected_workflow_shell}\njobs:\n  j1:\n    defaults:\n      run:\n        shell: sh\n    steps:\n      - name: SpaceBeforeColon\n        shell : sh\n        run : echo s1\n      - name: CommentBeforePlain\n        run: # harmless comment\n          echo s2\n      - name: EscapedDoubleQuoted\n        \"sh\\x65ll\": sh\n        \"r\\x75n\": \"# note\\necho s3\"\n      - name: ExplicitKey\n        ? shell\n        : sh\n        ? run\n        : echo s4\n      -   run: |\n            echo s5\n          shell: sh\n  j2:\n    steps: [{{ name: FlowSeq, shell: sh, run: \"echo s6\" }}]\n  j3:\n    steps:\n      - &s {{ name: AnchoredFlow, shell: sh, run: \"echo s7\" }}\n"
    );
    let mut adv_errs = Vec::new();
    let adv_blocks = extract_workflow_runs(
        "self-test-adversarial.yml",
        &adversarial_yaml,
        expected_shebang,
        expected_workflow_shell,
        &mut adv_errs,
    );
    let override_count =
        adv_errs.iter().filter(|e| e.contains("forbidden") && e.contains("shell override")).count();
    if override_count != 7 {
        failures.push(format!(
            "self-test `adversarial_overrides` failed: expected 7 shell override errors, got {override_count}: {adv_errs:?}"
        ));
    }
    if adv_blocks.len() == 7 {
        if adv_blocks[1].body.as_inner().contains("harmless")
            || !adv_blocks[1].body.as_inner().ends_with("echo s2\n")
        {
            failures
                .push(format!("self-test `comment_before_plain` failed: {:?}", adv_blocks[1].body));
        }
        if !adv_blocks[2].body.as_inner().ends_with("# note\necho s3\n") {
            failures
                .push(format!("self-test `escaped_newline_run` failed: {:?}", adv_blocks[2].body));
        }
    } else {
        failures.push(format!(
            "self-test `adversarial_runs` failed: expected 7 extracted run blocks, got {}: {adv_blocks:?}",
            adv_blocks.len()
        ));
    }

    if check_just_json {
        let test_justfile = format!(
            concat!(
                "set shell := [\"bash\", \"--noprofile\", \"--norc\", \"-o\", \"errexit\", \"-o\", \"errtrace\", \"-o\", \"nounset\", \"-o\", \"pipefail\", \"-c\"]\n\n",
                "bar:\n    echo bar\n\n",
                "two-space:\n  echo two\n\n",
                "tabbed:\n\t{shebang}\n\techo tab\n\n",
                "ws-blank:\n    echo before\n  \n    echo after\n\n",
                "multiline-dep: \\\n    bar\n  #!/usr/bin/env sh\n  echo bad\n\n",
                "multiline-param \\\n  arg=\"a:=b\":\n    #!/usr/bin/env sh\n    echo {{{{arg}}}}\n\n",
                "[script(\"sh\")]\nscript-weak:\n    echo weak\n\n",
                "[script]\nscript-default:\n    echo default\n",
            ),
            shebang = expected_shebang,
        );
        match TempEntryName::try_new(format!(
            "verin_check_shell_selftest_{}.just",
            std::process::id()
        )) {
            Err(err) => failures.push(format!("self-test `justfile_temp_name` failed: {err}")),
            Ok(temp_name) => {
                let guard = TempFileGuard::in_system_temp(&temp_name);
                if let Err(err) = fs::write(guard.path(), &test_justfile) {
                    failures.push(format!("self-test `justfile_write` failed: {err}"));
                } else {
                    match dump_justfile_json(guard.path()) {
                        Err(err) => {
                            failures.push(format!("self-test `justfile_dump` failed: {err}"));
                        }
                        Ok(doc) => {
                            let mut j_errs = Vec::new();
                            let recs = extract_justfile_recipes_json(
                                &doc,
                                "",
                                strict_interp,
                                expected_shebang,
                                &mut j_errs,
                            );
                            if recs.len() != 8 {
                                failures.push(format!(
                                    "self-test `justfile_count` failed: expected 8 recipes, got {}",
                                    recs.len()
                                ));
                            }
                            let shebang_errs =
                                j_errs.iter().filter(|e| e.starts_with("[shebang]")).count();
                            let script_errs =
                                j_errs.iter().filter(|e| e.starts_with("[script-attr]")).count();
                            let tmpl_errs =
                                j_errs.iter().filter(|e| e.starts_with("[template]")).count();
                            if shebang_errs != 2 || script_errs != 2 || tmpl_errs != 1 {
                                failures.push(format!(
                                    "self-test `justfile_bypasses` failed: expected (2 shebang, 2 script-attr, 1 template), got ({shebang_errs}, {script_errs}, {tmpl_errs}): {j_errs:?}"
                                ));
                            }
                        }
                    }
                }
            }
        }
    }

    for should_match in [
        "#!/bin/sh",
        "#!/bin/sh -e",
        "#!/bin/sh ",
        "#!/usr/bin/env -S sh -eu",
        "#!/usr/bin/env bash",
        "#!/bin/dash",
        "#!/bin/ksh",
        "#!/bin/zsh",
    ] {
        if !is_shell_shebang(should_match) {
            failures.push(format!(
                "self-test `is_shell_shebang` failed: expected true for `{should_match}`"
            ));
        }
    }
    for should_skip in
        ["#!/usr/bin/env rust-script", "#!/usr/bin/env -S python3 -u", "not a shebang"]
    {
        if is_shell_shebang(should_skip) {
            failures.push(format!(
                "self-test `is_shell_shebang` failed: expected false for `{should_skip}`"
            ));
        }
    }

    // Unconditional thin-justfile fallback self-tests (always active in CI without `just`).
    let thin_bad = format!(
        concat!(
            "{set_shell}\n\n",
            "set shell := [\"sh\", \"-c\"]\n",
            "import \"other.just\"\n",
            "mod sub\n",
            "wrapped \\\n",
            "  arg=\"a\":\n",
            "    echo $BAD\n",
            "[private, script(\"sh\")]\n",
            "s1:\n",
            "    echo weak\n",
            "[ script ]\n",
            "s2:\n",
            "    echo weak2\n",
            "ok:\n",
            "    cargo xtask check\n",
        ),
        set_shell = EXPECTED_SET_SHELL_LINE,
    );
    let mut thin_errs = Vec::new();
    let thin_blocks = extract_thin_justfile_recipes(&thin_bad, expected_shebang, &mut thin_errs);
    let thin_script_errs = thin_errs.iter().filter(|e| e.starts_with("[script-attr]")).count();
    let thin_syntax_errs = thin_errs.iter().filter(|e| e.starts_with("[just-syntax]")).count();
    if thin_script_errs != 2 || thin_syntax_errs < 5 {
        failures.push(format!(
            "self-test `thin_justfile_fail_closed` failed: expected (2 script-attr, >=5 syntax), got ({thin_script_errs}, {thin_syntax_errs}): {thin_errs:?}"
        ));
    }
    if !thin_blocks.iter().any(|b| b.name == "ok") {
        failures.push(format!(
            "self-test `thin_justfile_valid_recipe` failed: missing `ok` recipe in {thin_blocks:?}"
        ));
    }

    // Case-insensitive GitHub Actions YAML keys (`Shell:`, `Run:`) must be audited.
    let mixed_case_yaml = format!(
        "Name: Mixed\nDefaults:\n  Run:\n    Shell: {expected_workflow_shell}\nJobs:\n  Build:\n    Steps:\n      - Name: MixedStep\n        Shell: sh\n        Run: echo mixed\n"
    );
    let mut mixed_errs = Vec::new();
    let mixed_blocks = extract_workflow_runs(
        "self-test-mixed-case.yml",
        &mixed_case_yaml,
        expected_shebang,
        expected_workflow_shell,
        &mut mixed_errs,
    );
    if !mixed_errs.iter().any(|e| e.contains("forbidden step shell override"))
        || mixed_blocks.len() != 1
    {
        failures.push(format!(
            "self-test `mixed_case_yaml` failed: errs={mixed_errs:?}, blocks={mixed_blocks:?}"
        ));
    }

    // Submodule with missing `set shell` in `just --dump` JSON must be rejected.
    let submod_json = serde_json::json!({
        "recipes": {},
        "settings": { "shell": null },
        "modules": {
            "sub": {
                "recipes": {
                    "weak": { "body": [["echo hi"]], "shebang": false, "attributes": [] }
                },
                "settings": { "shell": null },
                "modules": {}
            }
        }
    });
    let mut submod_errs = Vec::new();
    drop(extract_justfile_recipes_json(
        &submod_json,
        "",
        strict_interp,
        expected_shebang,
        &mut submod_errs,
    ));
    if !submod_errs.iter().any(|e| e.starts_with("[set-shell] justfile::sub:")) {
        failures.push(format!(
            "self-test `submodule_set_shell` failed: expected submodule set-shell error, got {submod_errs:?}"
        ));
    }

    if failures.is_empty() { Ok(()) } else { Err(failures) }
}

/// Runs shellcheck, shfmt, and strict-shell parity checks across `justfile`,
/// `scripts/` (if present), and `.github/workflows/*.yml`.
#[allow(clippy::too_many_lines)]
pub fn run(repo_root: &Path) -> Result<(), String> {
    let strict_interp: Vec<String> = STRICT_SHELL.iter().map(|s| (*s).to_owned()).collect();
    let expected_shebang = strict_shebang();
    let expected_workflow_shell = strict_workflow_shell();
    let use_just = has_just_cli();

    if let Err(failures) =
        run_self_tests(&strict_interp, &expected_shebang, &expected_workflow_shell, use_just)
    {
        return Err(format!("shell-lint self-test failures:\n{}", failures.join("\n")));
    }

    let mut errors = Vec::new();
    let mut checked_blocks = 0_usize;

    let justfile_path = repo_root.join("justfile");
    if justfile_path.exists() {
        let recipes = if use_just {
            let doc = dump_justfile_json(&justfile_path)?;
            let (parsed_interp, parsed_shebang, _) = parse_set_shell_json(&doc)?;
            extract_justfile_recipes_json(&doc, "", &parsed_interp, &parsed_shebang, &mut errors)
        } else {
            let content = fs::read_to_string(&justfile_path)
                .map_err(|e| format!("failed to read justfile: {e}"))?;
            extract_thin_justfile_recipes(&content, &expected_shebang, &mut errors)
        };
        for recipe in &recipes {
            let label = format!("justfile::{}", recipe.name);
            check_script(&label, recipe.body.as_inner(), &mut errors);
            checked_blocks += 1;
        }
    }

    let scripts_dir = repo_root.join("scripts");
    if scripts_dir.exists() {
        let mut paths = Vec::new();
        for entry in WalkDir::new(&scripts_dir) {
            match entry {
                Ok(e) if e.file_type().is_file() => paths.push(e.into_path()),
                Ok(_) => {}
                Err(err) => errors.push(format!("[io] failed walking scripts/: {err}")),
            }
        }
        paths.sort();
        for path in paths {
            let rel = path.strip_prefix(repo_root).unwrap_or(&path);
            let label = rel.display().to_string();
            let content = match fs::read_to_string(&path) {
                Ok(c) => c,
                Err(err) => {
                    errors.push(format!("[io] {label}: failed to read file: {err}"));
                    continue;
                }
            };
            let first_line = content.lines().next().unwrap_or("");
            if !is_shell_shebang(first_line) {
                continue;
            }
            if first_line != expected_shebang {
                errors.push(format!(
                    "[shebang] {label}: expected `{expected_shebang}`, found `{first_line}`"
                ));
            }
            check_script(&label, &content, &mut errors);
            checked_blocks += 1;
        }
    }

    let workflows_dir = repo_root.join(".github/workflows");
    match fs::read_dir(&workflows_dir) {
        Err(err) => errors.push(format!("[io] failed to read .github/workflows: {err}")),
        Ok(entries) => {
            let mut paths = Vec::new();
            for entry in entries {
                match entry {
                    Ok(e) => paths.push(e.path()),
                    Err(err) => {
                        errors.push(format!("[io] failed reading .github/workflows entry: {err}"));
                    }
                }
            }
            paths.sort();
            for path in paths {
                let ext = path.extension().and_then(|e| e.to_str());
                if !path.is_file() || !matches!(ext, Some("yml" | "yaml")) {
                    continue;
                }
                let rel = path.strip_prefix(repo_root).unwrap_or(&path);
                let path_label = rel.display().to_string();
                let yaml = match fs::read_to_string(&path) {
                    Ok(y) => y,
                    Err(err) => {
                        errors.push(format!("[io] {path_label}: failed to read workflow: {err}"));
                        continue;
                    }
                };
                let blocks = extract_workflow_runs(
                    &path_label,
                    &yaml,
                    &expected_shebang,
                    &expected_workflow_shell,
                    &mut errors,
                );
                for block in &blocks {
                    check_script(&block.label, block.body.as_inner(), &mut errors);
                    checked_blocks += 1;
                }
            }
        }
    }

    if checked_blocks == 0 {
        errors.push("[shell-lint] vacuous run: 0 shell blocks checked".to_owned());
    }

    if errors.is_empty() {
        println!(
            "shell-lint: {checked_blocks} shell blocks checked (shebang parity + shellcheck --enable=all + shfmt) — 0 violations"
        );
        Ok(())
    } else {
        Err(format!(
            "{}\n\nshell-lint: FAILED with {} violation(s)",
            errors.join("\n\n"),
            errors.len()
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::{
        STRICT_SHELL, extract_thin_justfile_recipes, has_just_cli, run_self_tests, strict_shebang,
        strict_workflow_shell,
    };

    #[test]
    fn workflow_and_shebang_self_tests_pass() {
        let strict: Vec<String> = STRICT_SHELL.iter().map(|s| (*s).to_owned()).collect();
        run_self_tests(&strict, &strict_shebang(), &strict_workflow_shell(), has_just_cli())
            .unwrap();
    }

    #[test]
    fn thin_justfile_fallback_rejects_shebangs_and_missing_set_shell() {
        let mut errs = Vec::new();
        let bad = "foo:\n    #!/bin/sh\n    echo hi\n";
        drop(extract_thin_justfile_recipes(bad, &strict_shebang(), &mut errs));
        assert!(errs.iter().any(|e| e.starts_with("[shebang]")));
        assert!(errs.iter().any(|e| e.starts_with("[set-shell]")));
    }
}
