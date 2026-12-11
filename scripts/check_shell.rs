#!/usr/bin/env rust-script
//! ```cargo
//! [dependencies]
//! serde_json = "1.0"
//! walkdir = "2.5"
//! yaml-rust2 = "0.10"
//! ```
//!
//! Strict shell linter and formatter check for `justfile` recipes, shell
//! scripts in `scripts/`, and GitHub Actions `run:` blocks in
//! `.github/workflows/*.yml`:
//! 1. Parses `justfile` via `just --dump --dump-format json` (eliminating
//!    hand-rolled syntax heuristics) and verifies `set shell` options match
//!    every shebang recipe, `[script]` attribute, shell script under
//!    `scripts/` (recursively), and top-level `defaults.run.shell` in every
//!    GitHub Actions workflow (rejecting any weaker job-level or step-level
//!    `shell:` override via a real YAML 1.2 AST parser).
//! 2. Verifies zero `{{...}}` template interpolations inside shebang/script
//!    recipes (use `[positional-arguments]` + `"$1"` so every block is pure
//!    bash).
//! 3. Runs `shellcheck --enable=all --severity=style --shell=bash` on every
//!    block.
//! 4. Runs `shfmt --binary-next-line --case-indent --diff --indent 4
//!    --language-dialect bash --simplify --space-redirects` on every block.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

use serde_json::Value;
use walkdir::WalkDir;
use yaml_rust2::{Yaml, YamlLoader};

fn dump_justfile_json(path: &Path) -> Result<Value, String> {
    let output = Command::new("just")
        .args(["--dump", "--dump-format", "json", "--justfile"])
        .arg(path)
        .output()
        .map_err(|e| format!("failed to run `just --dump`: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("`just --dump` failed on {}: {}", path.display(), stderr.trim()));
    }
    serde_json::from_slice(&output.stdout)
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
        let s = arg
            .as_str()
            .ok_or_else(|| "justfile: non-string token in `set shell`".to_owned())?;
        parts.push(s.to_owned());
    }
    if parts.last().map(String::as_str) != Some("-c") {
        return Err("justfile: expected `set shell` to end with `\"-c\"`".to_owned());
    }
    parts.pop();
    if parts.is_empty() {
        return Err("justfile: empty `set shell`".to_owned());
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
    body: String,
}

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
            let full_name = if prefix.is_empty() {
                name.clone()
            } else {
                format!("{prefix}::{name}")
            };
            let label = format!("justfile::{full_name}");

            let mut is_script_attr = false;
            if let Some(attrs) = recipe.get("attributes").and_then(Value::as_array) {
                for attr in attrs {
                    if let Some(obj) = attr.as_object() {
                        if let Some(script_val) = obj.get("script") {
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
            }

            let Some(body_lines) = recipe.get("body").and_then(Value::as_array) else {
                continue;
            };
            if body_lines.is_empty() {
                continue;
            }

            let is_shebang = recipe
                .get("shebang")
                .and_then(Value::as_bool)
                .unwrap_or(false);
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
                let first = raw_lines.first().map(String::as_str).unwrap_or("");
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
                        raw.strip_prefix('@')
                            .or_else(|| raw.strip_prefix('-'))
                            .unwrap_or(raw)
                    };
                    script_lines.push(cleaned.to_owned());
                }
                let mut text = script_lines.join("\n");
                text.push('\n');
                text
            };

            blocks.push(RecipeBlock { name: full_name, body });
        }
    }

    if let Some(modules) = doc.get("modules").and_then(Value::as_object) {
        let mut mod_names: Vec<&String> = modules.keys().collect();
        mod_names.sort();
        for mod_name in mod_names {
            let sub_prefix = if prefix.is_empty() {
                mod_name.clone()
            } else {
                format!("{prefix}::{mod_name}")
            };
            blocks.extend(extract_justfile_recipes_json(
                &modules[mod_name],
                &sub_prefix,
                strict_interp,
                expected_shebang,
                errors,
            ));
        }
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
    body: String,
}

fn yaml_get<'a>(doc: &'a Yaml, key: &str) -> Option<&'a Yaml> {
    let map = doc.as_hash()?;
    map.get(&Yaml::String(key.to_owned()))
}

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

    // 1. Enforce exact top-level `defaults.run.shell`.
    let top_shell = yaml_get(root, "defaults")
        .and_then(|d| yaml_get(d, "run"))
        .and_then(|r| yaml_get(r, "shell"));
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

    // 2. Walk every job and step in `jobs:`.
    let Some(jobs_yaml) = yaml_get(root, "jobs") else {
        return blocks;
    };
    let Some(jobs_map) = jobs_yaml.as_hash() else {
        errors.push(format!("[workflow-yaml] {path_label}: `jobs` must be a YAML mapping"));
        return blocks;
    };

    for (job_key, job_val) in jobs_map {
        let job_name = job_key.as_str().unwrap_or("unnamed-job");

        // Reject any weaker or non-string job-level `defaults.run.shell` override.
        if let Some(job_shell) = yaml_get(job_val, "defaults")
            .and_then(|d| yaml_get(d, "run"))
            .and_then(|r| yaml_get(r, "shell"))
        {
            match job_shell.as_str() {
                Some(val) if val == expected_workflow_shell => {}
                Some(val) => {
                    errors.push(format!(
                        "[workflow-shell] {path_label}::{job_name}: forbidden job shell override `{val}` (must match `{expected_workflow_shell}`)"
                    ));
                }
                None => {
                    errors.push(format!(
                        "[workflow-shell] {path_label}::{job_name}: non-string job `defaults.run.shell` override"
                    ));
                }
            }
        }

        let Some(steps_yaml) = yaml_get(job_val, "steps") else {
            continue;
        };
        let Some(steps) = steps_yaml.as_vec() else {
            errors.push(format!(
                "[workflow-yaml] {path_label}::{job_name}: `steps` must be a YAML sequence"
            ));
            continue;
        };

        for (idx, step) in steps.iter().enumerate() {
            if step.as_hash().is_none() {
                errors.push(format!(
                    "[workflow-yaml] {path_label}::{job_name}: step {} must be a YAML mapping",
                    idx + 1
                ));
                continue;
            }
            let step_name = yaml_get(step, "name")
                .and_then(Yaml::as_str)
                .map_or_else(|| format!("step-{}", idx + 1), str::to_owned);
            let label = format!("{path_label}::{step_name}");

            // Reject any weaker or non-string step-level `shell:` override.
            if let Some(step_shell) = yaml_get(step, "shell") {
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

            if let Some(run_yaml) = yaml_get(step, "run") {
                match run_yaml.as_str() {
                    Some(cmd) if !cmd.trim().is_empty() => {
                        let body = format!("{expected_shebang}\n{}\n", cmd.trim_end_matches('\n'));
                        blocks.push(WorkflowBlock { label, body });
                    }
                    Some(_) => {
                        errors.push(format!("[workflow-shell] {label}: empty `run:` command"));
                    }
                    None => {
                        errors.push(format!(
                            "[workflow-shell] {label}: non-string `run:` value"
                        ));
                    }
                }
            }
        }
    }

    blocks
}

fn run_self_tests(
    strict_interp: &[String],
    expected_shebang: &str,
    expected_workflow_shell: &str,
) -> Result<(), Vec<String>> {
    let mut failures = Vec::new();

    // 1. Valid top-level defaults.run.shell + |+, >, >-, >+, |2 + action `with.shell` (no false positive).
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
    if blocks.len() != 5 {
        failures.push(format!(
            "self-test `block_scalars` failed: expected 5 run blocks, got {}",
            blocks.len()
        ));
    } else {
        if !blocks[0].body.ends_with("echo one\n") {
            failures.push(format!("self-test `|+` unexpected body: {:?}", blocks[0].body));
        }
        if !blocks[1].body.ends_with("echo two\n") {
            failures.push(format!("self-test `>` unexpected body: {:?}", blocks[1].body));
        }
        if !blocks[2].body.ends_with("echo three\n") {
            failures.push(format!("self-test `>-` unexpected body: {:?}", blocks[2].body));
        }
        if !blocks[3].body.ends_with("echo four\n") {
            failures.push(format!("self-test `>+` unexpected body: {:?}", blocks[3].body));
        }
        if !blocks[4].body.contains("if true; then\n") {
            failures.push(format!("self-test `|2` unexpected body: {:?}", blocks[4].body));
        }
    }

    // 2. Job-scoped shell alone must NOT satisfy top-level defaults.run.shell.
    let nested_only_yaml = format!(
        "name: Test\njobs:\n  build:\n    defaults:\n      run:\n        shell: {expected_workflow_shell}\n    steps:\n      - name: Run\n        run: echo ok\n"
    );
    let mut nested_errs = Vec::new();
    let _ = extract_workflow_runs(
        "self-test-nested.yml",
        &nested_only_yaml,
        expected_shebang,
        expected_workflow_shell,
        &mut nested_errs,
    );
    if !nested_errs
        .iter()
        .any(|e| e.contains("missing top-level `defaults.run.shell"))
    {
        failures.push(format!(
            "self-test `nested_only_defaults` failed: expected missing top-level error, got {nested_errs:?}"
        ));
    }

    // 3. Adversarial YAML 1.2 shell overrides & run encodings must ALL be parsed and caught:
    //    - spaces before colon (`shell : sh`, `run : ...`)
    //    - flow sequence/mapping (`steps: [{ shell: sh, run: ... }]`)
    //    - anchored flow mapping (`- &s { shell: sh, run: ... }`)
    //    - YAML `# comment` before next-line plain `run:` scalar
    //    - double-quoted escape keys (`"sh\x65ll": sh`) & `\n` escapes in `run:`
    //    - explicit `? key` mapping entries
    //    - extra spaces after `-` (`-   run: |` with sibling `shell: sh`)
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
    // 1 job override + 6 step overrides = 7 shell override errors.
    let override_count = adv_errs
        .iter()
        .filter(|e| e.contains("forbidden") && e.contains("shell override"))
        .count();
    if override_count != 7 {
        failures.push(format!(
            "self-test `adversarial_overrides` failed: expected 7 shell override errors, got {override_count}: {adv_errs:?}"
        ));
    }
    if adv_blocks.len() != 7 {
        failures.push(format!(
            "self-test `adversarial_runs` failed: expected 7 extracted run blocks, got {}: {adv_blocks:?}",
            adv_blocks.len()
        ));
    } else {
        // CommentBeforePlain must NOT fold the YAML comment into the bash command.
        if adv_blocks[1].body.contains("harmless") || !adv_blocks[1].body.ends_with("echo s2\n") {
            failures.push(format!(
                "self-test `comment_before_plain` failed: {:?}",
                adv_blocks[1].body
            ));
        }
        // Double-quoted `\n` escape must unescape into a real newline before `echo s3`.
        if !adv_blocks[2].body.ends_with("# note\necho s3\n") {
            failures.push(format!(
                "self-test `escaped_newline_run` failed: {:?}",
                adv_blocks[2].body
            ));
        }
    }

    // 4. Justfile JSON AST auditing: dynamic indents, multiline headers, `:=` default args,
    //    `[script]` / `[script("sh")]` attributes, and `{{...}}` in shebang recipes.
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
    let tmp_path = std::env::temp_dir().join(format!(
        "verin_check_shell_selftest_{}.just",
        std::process::id()
    ));
    if let Err(err) = fs::write(&tmp_path, &test_justfile) {
        failures.push(format!("self-test `justfile_write` failed: {err}"));
    } else {
        let dump_res = dump_justfile_json(&tmp_path);
        let _ = fs::remove_file(&tmp_path);
        match dump_res {
            Err(err) => failures.push(format!("self-test `justfile_dump` failed: {err}")),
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
                let shebang_errs = j_errs.iter().filter(|e| e.starts_with("[shebang]")).count();
                let script_errs = j_errs.iter().filter(|e| e.starts_with("[script-attr]")).count();
                let tmpl_errs = j_errs.iter().filter(|e| e.starts_with("[template]")).count();
                if shebang_errs != 2 || script_errs != 2 || tmpl_errs != 1 {
                    failures.push(format!(
                        "self-test `justfile_bypasses` failed: expected (2 shebang, 2 script-attr, 1 template), got ({shebang_errs}, {script_errs}, {tmpl_errs}): {j_errs:?}"
                    ));
                }
            }
        }
    }

    // 5. Shell shebang detector catches flags and alternative POSIX/shell interpreters while ignoring rust-script.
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
    for should_skip in [
        "#!/usr/bin/env rust-script",
        "#!/usr/bin/env -S python3 -u",
        "not a shebang",
    ] {
        if is_shell_shebang(should_skip) {
            failures.push(format!(
                "self-test `is_shell_shebang` failed: expected false for `{should_skip}`"
            ));
        }
    }

    if failures.is_empty() { Ok(()) } else { Err(failures) }
}

fn run_stdin_tool(program: &str, args: &[&str], stdin_data: &str) -> Result<(), String> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("failed to spawn `{program}`: {e}"))?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(stdin_data.as_bytes())
            .map_err(|e| format!("failed writing stdin to `{program}`: {e}"))?;
    }

    let output = child
        .wait_with_output()
        .map_err(|e| format!("failed waiting for `{program}`: {e}"))?;

    if output.status.success() {
        Ok(())
    } else {
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        let mut msg = String::new();
        if !stdout.trim().is_empty() {
            msg.push_str(stdout.trim_end());
        }
        if !stderr.trim().is_empty() {
            if !msg.is_empty() {
                msg.push('\n');
            }
            msg.push_str(stderr.trim_end());
        }
        Err(msg)
    }
}

fn check_script(label: &str, content: &str, errors: &mut Vec<String>) {
    if let Err(err) = run_stdin_tool(
        "shellcheck",
        &["--enable=all", "--severity=style", "--shell=bash", "-"],
        content,
    ) {
        errors.push(format!("[shellcheck] {label}:\n{err}"));
    }

    if let Err(err) = run_stdin_tool(
        "shfmt",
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

fn main() -> ExitCode {
    let just_doc = match dump_justfile_json(Path::new("justfile")) {
        Ok(doc) => doc,
        Err(e) => {
            eprintln!("check_shell: {e}");
            return ExitCode::FAILURE;
        }
    };

    let (strict_interp, expected_shebang, expected_workflow_shell) =
        match parse_set_shell_json(&just_doc) {
            Ok(triple) => triple,
            Err(e) => {
                eprintln!("check_shell: {e}");
                return ExitCode::FAILURE;
            }
        };

    if let Err(failures) =
        run_self_tests(&strict_interp, &expected_shebang, &expected_workflow_shell)
    {
        for err in &failures {
            eprintln!("check_shell self-test: {err}");
        }
        return ExitCode::FAILURE;
    }

    let mut errors: Vec<String> = Vec::new();
    let recipes = extract_justfile_recipes_json(
        &just_doc,
        "",
        &strict_interp,
        &expected_shebang,
        &mut errors,
    );
    let mut checked_blocks = 0usize;

    for recipe in &recipes {
        let label = format!("justfile::{}", recipe.name);
        check_script(&label, &recipe.body, &mut errors);
        checked_blocks += 1;
    }

    let scripts_dir = Path::new("scripts");
    if scripts_dir.exists() {
        let mut paths: Vec<PathBuf> = WalkDir::new(scripts_dir)
            .into_iter()
            .filter_map(Result::ok)
            .filter(|e| e.file_type().is_file())
            .map(|e| e.into_path())
            .collect();
        paths.sort();
        for path in paths {
            let Ok(content) = fs::read_to_string(&path) else {
                continue;
            };
            let first_line = content.lines().next().unwrap_or("");
            if !is_shell_shebang(first_line) {
                continue;
            }
            let label = path.display().to_string();
            if first_line != expected_shebang {
                errors.push(format!(
                    "[shebang] {label}: expected `{expected_shebang}`, found `{first_line}`"
                ));
            }
            check_script(&label, &content, &mut errors);
            checked_blocks += 1;
        }
    }

    let workflows_dir = Path::new(".github/workflows");
    if let Ok(entries) = fs::read_dir(workflows_dir) {
        let mut paths: Vec<_> = entries.flatten().map(|e| e.path()).collect();
        paths.sort();
        for path in paths {
            let ext = path.extension().and_then(|e| e.to_str());
            if !path.is_file() || !matches!(ext, Some("yml" | "yaml")) {
                continue;
            }
            let Ok(yaml) = fs::read_to_string(&path) else {
                continue;
            };
            let path_label = path.display().to_string();
            let blocks = extract_workflow_runs(
                &path_label,
                &yaml,
                &expected_shebang,
                &expected_workflow_shell,
                &mut errors,
            );
            for block in &blocks {
                check_script(&block.label, &block.body, &mut errors);
                checked_blocks += 1;
            }
        }
    }

    if errors.is_empty() {
        println!(
            "check_shell: {checked_blocks} shell blocks checked (shebang parity + shellcheck --enable=all + shfmt) — 0 violations"
        );
        ExitCode::SUCCESS
    } else {
        for err in &errors {
            eprintln!("{err}\n");
        }
        eprintln!("check_shell: FAILED with {} violation(s)", errors.len());
        ExitCode::FAILURE
    }
}
