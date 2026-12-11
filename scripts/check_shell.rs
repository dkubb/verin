#!/usr/bin/env rust-script
//! ```cargo
//! [dependencies]
//! ```
//!
//! Strict shell linter and formatter check for `justfile` recipes, shell
//! scripts in `scripts/`, and GitHub Actions `run:` blocks in
//! `.github/workflows/*.yml`:
//! 1. Verifies `justfile` `set shell` options match the shebang of every
//!    shebang recipe, every shell script in `scripts/`, and
//!    `defaults.run.shell` in every GitHub Actions workflow.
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
        while i < lines.len() {
            let l = lines[i];
            if let Some(stripped) = l.strip_prefix("    ") {
                raw_lines.push(stripped.to_owned());
                i += 1;
            } else if l.is_empty() {
                raw_lines.push(String::new());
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BlockScalarKind {
    Literal,
    Folded,
}

fn parse_block_scalar_kind(after: &str) -> Option<(BlockScalarKind, Option<usize>)> {
    // Strip optional trailing YAML comment (`| # comment`).
    let header = match after.find('#') {
        Some(idx) if idx == 0 || after[..idx].ends_with(char::is_whitespace) => after[..idx].trim(),
        _ => after.trim(),
    };
    let mut chars = header.chars();
    let kind = match chars.next()? {
        '|' => BlockScalarKind::Literal,
        '>' => BlockScalarKind::Folded,
        _ => return None,
    };
    let mut saw_chomp = false;
    let mut explicit_indent: Option<usize> = None;
    for ch in chars {
        match ch {
            '+' | '-' if !saw_chomp => saw_chomp = true,
            '1'..='9' if explicit_indent.is_none() => {
                explicit_indent = ch.to_digit(10).map(|d| d as usize);
            }
            _ => return None,
        }
    }
    Some((kind, explicit_indent))
}

fn strip_yaml_quotes(raw: &str) -> &str {
    let trimmed = raw.trim();
    if trimmed.len() >= 2
        && ((trimmed.starts_with('"') && trimmed.ends_with('"'))
            || (trimmed.starts_with('\'') && trimmed.ends_with('\'')))
    {
        &trimmed[1..trimmed.len() - 1]
    } else {
        trimmed
    }
}

fn parse_yaml_mapping_line(trimmed: &str) -> Option<(Option<usize>, &str, &str)> {
    let (seq_key_offset, rest) = if let Some(after_dash) = trimmed.strip_prefix("- ") {
        let trimmed_rest = after_dash.trim_start();
        let key_offset = trimmed.len() - trimmed_rest.len();
        (Some(key_offset), trimmed_rest)
    } else {
        (None, trimmed)
    };
    let (key, after_colon) = if rest.starts_with('"') || rest.starts_with('\'') {
        let quote = rest.as_bytes()[0] as char;
        let close = rest[1..].find(quote)? + 1;
        let tail = &rest[close + 1..];
        let after_colon = tail.strip_prefix(':')?;
        (&rest[1..close], after_colon)
    } else {
        let colon = rest.find(':')?;
        let key = &rest[..colon];
        if key.is_empty() || key.contains(char::is_whitespace) {
            return None;
        }
        (key, &rest[colon + 1..])
    };
    if key.is_empty() {
        return None;
    }
    if !after_colon.is_empty() && !after_colon.starts_with(char::is_whitespace) {
        return None;
    }
    Some((seq_key_offset, key, after_colon.trim()))
}

fn fold_yaml_block(body_lines: &[String]) -> String {
    let mut out = String::new();
    let mut prev_was_regular = false;
    let mut pending_blanks = 0usize;

    for line in body_lines {
        if line.is_empty() {
            pending_blanks += 1;
            continue;
        }
        let is_more_indented = line.starts_with(' ') || line.starts_with('\t');
        if !out.is_empty() {
            if pending_blanks > 0 {
                for _ in 0..pending_blanks {
                    out.push('\n');
                }
            } else if prev_was_regular && !is_more_indented {
                out.push(' ');
            } else {
                out.push('\n');
            }
        }
        pending_blanks = 0;
        out.push_str(line);
        prev_was_regular = !is_more_indented;
    }
    out
}

fn extract_workflow_runs(
    path_label: &str,
    yaml: &str,
    expected_shebang: &str,
    expected_workflow_shell: &str,
    errors: &mut Vec<String>,
) -> Vec<WorkflowBlock> {
    let mut blocks = Vec::new();
    let lines: Vec<&str> = yaml.lines().collect();
    let mut saw_top_level_default_shell = false;
    let mut current_step = String::from("unnamed-step");
    let mut key_stack: Vec<(usize, String)> = Vec::new();
    let mut i = 0;

    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim_start();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            i += 1;
            continue;
        }
        let indent = line.len() - trimmed.len();
        let line_no = i + 1;

        // Reject YAML flow mappings (`{ ... }`) fail-closed so shell/run keys
        // cannot be smuggled past block-style auditing.
        let flow_candidate = trimmed
            .strip_prefix("- ")
            .map_or(trimmed, str::trim_start);
        if flow_candidate.starts_with('{') {
            errors.push(format!(
                "[workflow-shell] {path_label}:{line_no}: YAML flow mapping `{{...}}` is forbidden in workflows; use block-style YAML"
            ));
            i += 1;
            continue;
        }

        // Track sequence items (`- ...`) and mapping keys by exact column indent.
        if let Some((seq_key_offset, key, after)) = parse_yaml_mapping_line(trimmed) {
            while key_stack.last().is_some_and(|(k_indent, _)| *k_indent >= indent) {
                key_stack.pop();
            }
            let effective_indent = if let Some(key_offset) = seq_key_offset {
                key_stack.push((indent, String::from("-")));
                indent + key_offset
            } else {
                indent
            };

            if after.starts_with('{') {
                errors.push(format!(
                    "[workflow-shell] {path_label}:{line_no}: YAML flow mapping value on `{key}:` is forbidden in workflows; use block-style YAML"
                ));
                i += 1;
                continue;
            }

            if key == "name" && (seq_key_offset.is_some() || effective_indent >= 6) {
                current_step = strip_yaml_quotes(after).to_owned();
            }

            if key == "shell" {
                let shell_val = strip_yaml_quotes(after);
                let is_top_level_defaults_run = key_stack.len() == 2
                    && key_stack[0].0 == 0
                    && key_stack[0].1 == "defaults"
                    && key_stack[1].1 == "run";
                if is_top_level_defaults_run {
                    if shell_val == expected_workflow_shell {
                        saw_top_level_default_shell = true;
                    } else {
                        errors.push(format!(
                            "[workflow-shell] {path_label}:{line_no}: top-level `defaults.run.shell` is `{shell_val}`, expected `{expected_workflow_shell}`"
                        ));
                    }
                } else if shell_val != expected_workflow_shell {
                    errors.push(format!(
                        "[workflow-shell] {path_label}:{line_no}: forbidden shell override `{shell_val}` (must match `{expected_workflow_shell}`)"
                    ));
                }
            }

            if let Some((kind, explicit_indent)) = parse_block_scalar_kind(after) {
                let block_parent_indent = effective_indent;
                i += 1;
                let mut block_indent: Option<usize> =
                    explicit_indent.map(|offset| block_parent_indent + offset);
                let mut body_lines: Vec<String> = Vec::new();
                while i < lines.len() {
                    let l = lines[i];
                    if l.trim().is_empty() {
                        body_lines.push(String::new());
                        i += 1;
                        continue;
                    }
                    let l_indent = l.len() - l.trim_start().len();
                    if l_indent <= block_parent_indent {
                        break;
                    }
                    let base = *block_indent.get_or_insert(l_indent);
                    let dedented = if l.len() >= base { &l[base..] } else { l.trim_start() };
                    body_lines.push(dedented.to_owned());
                    i += 1;
                }
                while body_lines.last().is_some_and(String::is_empty) {
                    body_lines.pop();
                }
                if key == "run" {
                    let body_rendered = match kind {
                        BlockScalarKind::Literal => body_lines.join("\n"),
                        BlockScalarKind::Folded => fold_yaml_block(&body_lines),
                    };
                    let text = format!("{expected_shebang}\n{body_rendered}\n");
                    blocks.push(WorkflowBlock {
                        label: format!("{path_label}::{current_step}"),
                        body: text,
                    });
                }
                continue;
            } else if key == "run"
                && !key_stack.last().is_some_and(|(_, parent)| parent == "defaults")
            {
                // Step `run:` plain or quoted scalar, including next-line and
                // multiline continuation scalars folded with spaces per YAML.
                let mut parts: Vec<String> = Vec::new();
                if !after.is_empty() {
                    parts.push(after.to_owned());
                }
                i += 1;
                while i < lines.len() {
                    let l = lines[i];
                    let l_trimmed = l.trim();
                    if l_trimmed.is_empty() {
                        i += 1;
                        continue;
                    }
                    let l_indent = l.len() - l.trim_start().len();
                    if l_indent <= effective_indent {
                        break;
                    }
                    parts.push(l_trimmed.to_owned());
                    i += 1;
                }
                let joined = parts.join(" ");
                let cmd = strip_yaml_quotes(&joined);
                if cmd.is_empty() {
                    errors.push(format!(
                        "[workflow-shell] {path_label}:{line_no}: empty `run:` scalar"
                    ));
                } else {
                    let text = format!("{expected_shebang}\n{cmd}\n");
                    blocks.push(WorkflowBlock {
                        label: format!("{path_label}::{current_step}"),
                        body: text,
                    });
                }
                continue;
            }

            if after.is_empty() {
                key_stack.push((effective_indent, key.to_owned()));
            }
        } else if trimmed == "-" || trimmed.starts_with("- ") {
            while key_stack.last().is_some_and(|(k_indent, _)| *k_indent >= indent) {
                key_stack.pop();
            }
            key_stack.push((indent, String::from("-")));
        }

        i += 1;
    }

    if !saw_top_level_default_shell {
        errors.push(format!(
            "[workflow-shell] {path_label}: missing top-level `defaults.run.shell: {expected_workflow_shell}`"
        ));
    }

    blocks
}

fn run_self_tests(expected_shebang: &str, expected_workflow_shell: &str) -> Result<(), Vec<String>> {
    let mut failures = Vec::new();

    // 1. Valid top-level defaults.run.shell + |+, >, >-, >+ block scalars.
    let valid_yaml = format!(
        "name: Test\ndefaults:\n  run:\n    shell: {expected_workflow_shell}\njobs:\n  build:\n    steps:\n      - name: LiteralPlus\n        run: |+\n          echo one\n      - name: FoldedPlain\n        run: >\n          echo\n          two\n      - name: FoldedStrip\n        run: >-\n          echo\n          three\n      - name: FoldedKeep\n        run: >+\n          echo\n          four\n      - name: NonRunBlock\n        with:\n          note: |\n            shell: sh\n"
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
    if blocks.len() != 4 {
        failures.push(format!(
            "self-test `block_scalars` failed: expected 4 run blocks, got {}",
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

    // 3. Weaker step-level shell override must be rejected even with valid top-level defaults.
    let step_override_yaml = format!(
        "name: Test\ndefaults:\n  run:\n    shell: {expected_workflow_shell}\njobs:\n  build:\n    steps:\n      - name: Weak\n        shell: bash\n        run: echo weak\n"
    );
    let mut step_errs = Vec::new();
    let _ = extract_workflow_runs(
        "self-test-step-override.yml",
        &step_override_yaml,
        expected_shebang,
        expected_workflow_shell,
        &mut step_errs,
    );
    if !step_errs.iter().any(|e| e.contains("forbidden shell override")) {
        failures.push(format!(
            "self-test `weak_step_shell` failed: expected override error, got {step_errs:?}"
        ));
    }

    // 4. Weaker job-level defaults.run.shell override must be rejected.
    let job_override_yaml = format!(
        "name: Test\ndefaults:\n  run:\n    shell: {expected_workflow_shell}\njobs:\n  build:\n    defaults:\n      run:\n        shell: sh\n    steps:\n      - name: WeakJob\n        run: echo weak\n"
    );
    let mut job_errs = Vec::new();
    let _ = extract_workflow_runs(
        "self-test-job-override.yml",
        &job_override_yaml,
        expected_shebang,
        expected_workflow_shell,
        &mut job_errs,
    );
    if !job_errs.iter().any(|e| e.contains("forbidden shell override")) {
        failures.push(format!(
            "self-test `weak_job_shell` failed: expected override error, got {job_errs:?}"
        ));
    }

    // 5. Sibling `shell:` after `- run: |` (including extra spaces after `-`) must terminate the block and be checked.
    let seq_run_override_yaml = format!(
        "name: Test\ndefaults:\n  run:\n    shell: {expected_workflow_shell}\njobs:\n  build:\n    steps:\n      -   run: |\n            echo hi\n          shell: sh\n"
    );
    let mut seq_errs = Vec::new();
    let seq_blocks = extract_workflow_runs(
        "self-test-seq-override.yml",
        &seq_run_override_yaml,
        expected_shebang,
        expected_workflow_shell,
        &mut seq_errs,
    );
    if seq_blocks.len() != 1 || !seq_blocks[0].body.ends_with("echo hi\n") {
        failures.push(format!(
            "self-test `seq_run_block_boundary` failed: got {seq_blocks:?}"
        ));
    }
    if !seq_errs.iter().any(|e| e.contains("forbidden shell override")) {
        failures.push(format!(
            "self-test `seq_run_sibling_shell` failed: expected override error, got {seq_errs:?}"
        ));
    }

    // 6. Next-line plain `run:`, multiline continuation `run:`, and quoted keys must be extracted/checked.
    let plain_and_quoted_yaml = format!(
        "name: Test\ndefaults:\n  run:\n    shell: {expected_workflow_shell}\njobs:\n  build:\n    steps:\n      - name: NextLinePlain\n        run:\n          echo nextline\n      - name: ContinuationPlain\n        run: echo first\n          && echo second\n      - name: QuotedKeys\n        \"shell\": sh\n        'run': \"echo quoted\"\n"
    );
    let mut pq_errs = Vec::new();
    let pq_blocks = extract_workflow_runs(
        "self-test-plain-quoted.yml",
        &plain_and_quoted_yaml,
        expected_shebang,
        expected_workflow_shell,
        &mut pq_errs,
    );
    if pq_blocks.len() != 3 {
        failures.push(format!(
            "self-test `plain_and_quoted` failed: expected 3 blocks, got {pq_blocks:?}"
        ));
    } else {
        if !pq_blocks[0].body.ends_with("echo nextline\n") {
            failures.push(format!("self-test `next_line_plain` got {:?}", pq_blocks[0].body));
        }
        if !pq_blocks[1].body.ends_with("echo first && echo second\n") {
            failures.push(format!("self-test `continuation_plain` got {:?}", pq_blocks[1].body));
        }
        if !pq_blocks[2].body.ends_with("echo quoted\n") {
            failures.push(format!("self-test `quoted_run` got {:?}", pq_blocks[2].body));
        }
    }
    if !pq_errs.iter().any(|e| e.contains("forbidden shell override")) {
        failures.push(format!(
            "self-test `quoted_shell_override` failed: expected override error, got {pq_errs:?}"
        ));
    }

    // 7. Flow mappings (`- { shell: sh, run: ... }`) must be rejected fail-closed.
    let flow_yaml = format!(
        "name: Test\ndefaults:\n  run:\n    shell: {expected_workflow_shell}\njobs:\n  build:\n    steps:\n      - {{ shell: sh, run: \"echo flow\" }}\n"
    );
    let mut flow_errs = Vec::new();
    let _ = extract_workflow_runs(
        "self-test-flow.yml",
        &flow_yaml,
        expected_shebang,
        expected_workflow_shell,
        &mut flow_errs,
    );
    if !flow_errs.iter().any(|e| e.contains("YAML flow mapping")) {
        failures.push(format!(
            "self-test `flow_mapping` failed: expected flow-mapping error, got {flow_errs:?}"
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
