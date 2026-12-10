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

struct WorkflowBlock {
    label: String,
    body: String,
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
    let mut saw_matching_default_shell = false;
    let mut current_step = String::from("unnamed-step");
    let mut i = 0;

    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim_start();
        let indent = line.len() - trimmed.len();

        if let Some(rest) = trimmed.strip_prefix("shell:") {
            if rest.trim() == expected_workflow_shell {
                saw_matching_default_shell = true;
            }
        }

        if let Some(rest) = trimmed.strip_prefix("- name:") {
            current_step = rest.trim().to_owned();
        } else if let Some(rest) = trimmed.strip_prefix("name:") {
            if indent >= 6 {
                current_step = rest.trim().to_owned();
            }
        }

        let run_rest = trimmed
            .strip_prefix("run:")
            .or_else(|| trimmed.strip_prefix("- run:"));
        if let Some(rest) = run_rest {
            let after = rest.trim();
            if after == "|" || after == "|-" {
                i += 1;
                let mut block_indent: Option<usize> = None;
                let mut body_lines: Vec<String> = Vec::new();
                while i < lines.len() {
                    let l = lines[i];
                    if l.trim().is_empty() {
                        body_lines.push(String::new());
                        i += 1;
                        continue;
                    }
                    let l_indent = l.len() - l.trim_start().len();
                    if l_indent <= indent {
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
                let mut text = String::from(expected_shebang);
                text.push('\n');
                text.push_str(&body_lines.join("\n"));
                text.push('\n');
                blocks.push(WorkflowBlock {
                    label: format!("{path_label}::{current_step}"),
                    body: text,
                });
                continue;
            } else if !after.is_empty() {
                let text = format!("{expected_shebang}\n{after}\n");
                blocks.push(WorkflowBlock {
                    label: format!("{path_label}::{current_step}"),
                    body: text,
                });
            }
        }

        i += 1;
    }

    if !saw_matching_default_shell {
        errors.push(format!(
            "[workflow-shell] {path_label}: expected `defaults.run.shell: {expected_workflow_shell}`"
        ));
    }

    blocks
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
