#!/usr/bin/env rust-script
//! ```cargo
//! [dependencies]
//! yaml-rust2 = "0.10"
//! ```
//!
//! Strict shell linter and formatter check for `justfile` recipes, shell
//! scripts in `scripts/`, and GitHub Actions `run:` blocks in
//! `.github/workflows/*.yml`:
//! 1. Verifies `justfile` `set shell` options match the shebang of every
//!    shebang recipe, every shell script in `scripts/`, and top-level
//!    `defaults.run.shell` in every GitHub Actions workflow (rejecting any
//!    weaker job-level or step-level `shell:` override via a real YAML 1.2
//!    AST parser).
//! 2. Verifies zero `{{...}}` template interpolations inside shebang recipes
//!    (use `[positional-arguments]` + `"$1"` so every block is pure bash).
//! 3. Runs `shellcheck --enable=all --severity=style --shell=bash` on every
//!    block.
//! 4. Runs `shfmt --binary-next-line --case-indent --diff --indent 4
//!    --language-dialect bash --simplify --space-redirects` on every block.

use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, ExitCode, Stdio};

use yaml_rust2::{Yaml, YamlLoader};

fn parse_set_shell(justfile: &str) -> Result<(String, String), String> {
    let line = justfile
        .lines()
        .find(|l| l.trim_start().starts_with("set shell :="))
        .ok_or_else(|| "justfile: missing `set shell := [...]` declaration".to_owned())?;
    let start = line
        .find('[')
        .ok_or_else(|| "justfile: malformed `set shell` (missing `[`)".to_owned())?;
    let end = line
        .rfind(']')
        .ok_or_else(|| "justfile: malformed `set shell` (missing `]`)".to_owned())?;
    let inner = &line[start + 1..end];
    let mut parts: Vec<String> = Vec::new();
    for raw in inner.split(',') {
        let trimmed = raw.trim();
        let unquoted = trimmed
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .ok_or_else(|| {
                format!("justfile: expected quoted token in `set shell`, got `{trimmed}`")
            })?;
        parts.push(unquoted.to_owned());
    }
    if parts.last().map(String::as_str) != Some("-c") {
        return Err("justfile: expected `set shell` to end with `\"-c\"`".to_owned());
    }
    parts.pop();
    if parts.is_empty() {
        return Err("justfile: empty `set shell`".to_owned());
    }
    let joined = parts.join(" ");
    Ok((format!("#!/usr/bin/env -S {joined}"), format!("{joined} {{0}}")))
}

struct RecipeBlock {
    name: String,
    is_shebang: bool,
    shebang: Option<String>,
    body: String,
}

fn extract_justfile_recipes(justfile: &str, expected_shebang: &str) -> Vec<RecipeBlock> {
    let mut recipes = Vec::new();
    let lines: Vec<&str> = justfile.lines().collect();
    let mut i = 0;

    while i < lines.len() {
        let line = lines[i];
        let is_header = !line.is_empty()
            && !line.starts_with(' ')
            && !line.starts_with('\t')
            && !line.starts_with('#')
            && !line.starts_with('[')
            && !line.starts_with("set ")
            && line.contains(':')
            && !line.contains(":=");

        if !is_header {
            i += 1;
            continue;
        }

        let name = line
            .split(':')
            .next()
            .unwrap_or("")
            .split_whitespace()
            .next()
            .unwrap_or("unknown")
            .to_owned();

        i += 1;
        let mut raw_lines: Vec<String> = Vec::new();
        let mut recipe_indent: Option<&str> = None;
        while i < lines.len() {
            let l = lines[i];
            if l.trim_matches([' ', '\t']).is_empty() {
                raw_lines.push(String::new());
                i += 1;
                continue;
            }
            let ws_len = l.len() - l.trim_start_matches([' ', '\t']).len();
            if ws_len == 0 {
                break;
            }
            let prefix = *recipe_indent.get_or_insert(&l[..ws_len]);
            if let Some(stripped) = l.strip_prefix(prefix) {
                raw_lines.push(stripped.to_owned());
                i += 1;
            } else {
                break;
            }
        }
        while raw_lines.last().is_some_and(String::is_empty) {
            raw_lines.pop();
        }
        if raw_lines.is_empty() {
            continue;
        }

        let is_shebang = raw_lines[0].starts_with("#!");
        let (shebang, body) = if is_shebang {
            let first = raw_lines[0].clone();
            let mut text = raw_lines.join("\n");
            text.push('\n');
            (Some(first), text)
        } else {
            let mut script_lines = Vec::with_capacity(raw_lines.len() + 1);
            script_lines.push(expected_shebang.to_owned());
            for raw in &raw_lines {
                let cleaned = raw
                    .strip_prefix('@')
                    .or_else(|| raw.strip_prefix('-'))
                    .unwrap_or(raw);
                script_lines.push(cleaned.to_owned());
            }
            let mut text = script_lines.join("\n");
            text.push('\n');
            (None, text)
        };

        recipes.push(RecipeBlock { name, is_shebang, shebang, body });
    }

    recipes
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

fn run_self_tests(expected_shebang: &str, expected_workflow_shell: &str) -> Result<(), Vec<String>> {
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

    // 4. Justfile recipes indented with 2 spaces, tabs, or containing whitespace-only blank lines must be extracted completely.
    let indent_justfile = format!(
        "two-space:\n  echo two\n\ntabbed:\n\t{expected_shebang}\n\techo tab\n\nws-blank:\n    echo before\n  \n    echo after\n"
    );
    let extracted_recipes = extract_justfile_recipes(&indent_justfile, expected_shebang);
    if extracted_recipes.len() != 3
        || extracted_recipes[0].name != "two-space"
        || !extracted_recipes[0].body.ends_with("echo two\n")
        || extracted_recipes[1].name != "tabbed"
        || !extracted_recipes[1].is_shebang
        || !extracted_recipes[1].body.ends_with("echo tab\n")
        || extracted_recipes[2].name != "ws-blank"
        || !extracted_recipes[2].body.contains("echo before")
        || !extracted_recipes[2].body.ends_with("echo after\n")
    {
        failures.push(format!(
            "self-test `justfile_indents` failed: got {} recipes",
            extracted_recipes.len()
        ));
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
    let justfile = match fs::read_to_string("justfile") {
        Ok(s) => s,
        Err(e) => {
            eprintln!("check_shell: failed to read justfile: {e}");
            return ExitCode::FAILURE;
        }
    };

    let (expected_shebang, expected_workflow_shell) = match parse_set_shell(&justfile) {
        Ok(pair) => pair,
        Err(e) => {
            eprintln!("check_shell: {e}");
            return ExitCode::FAILURE;
        }
    };

    if let Err(failures) = run_self_tests(&expected_shebang, &expected_workflow_shell) {
        for err in &failures {
            eprintln!("check_shell self-test: {err}");
        }
        return ExitCode::FAILURE;
    }

    let mut errors: Vec<String> = Vec::new();
    let recipes = extract_justfile_recipes(&justfile, &expected_shebang);
    let mut checked_blocks = 0usize;

    for recipe in &recipes {
        let label = format!("justfile::{}", recipe.name);
        if recipe.is_shebang {
            if recipe.shebang.as_deref() != Some(expected_shebang.as_str()) {
                errors.push(format!(
                    "[shebang] {label}: expected `{expected_shebang}`, found `{}`",
                    recipe.shebang.as_deref().unwrap_or("<none>")
                ));
            }
            if recipe.body.contains("{{") || recipe.body.contains("}}") {
                errors.push(format!(
                    "[template] {label}: shebang recipe must not use `{{{{...}}}}` interpolation; use `[positional-arguments]` and positional parameters"
                ));
            }
        }
        check_script(&label, &recipe.body, &mut errors);
        checked_blocks += 1;
    }

    let scripts_dir = Path::new("scripts");
    if let Ok(entries) = fs::read_dir(scripts_dir) {
        let mut paths: Vec<_> = entries.flatten().map(|e| e.path()).collect();
        paths.sort();
        for path in paths {
            if !path.is_file() {
                continue;
            }
            let Ok(content) = fs::read_to_string(&path) else {
                continue;
            };
            let first_line = content.lines().next().unwrap_or("");
            if !first_line.starts_with("#!") {
                continue;
            }
            if !first_line.contains("bash")
                && !first_line.ends_with("/sh")
                && !first_line.ends_with(" sh")
            {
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
