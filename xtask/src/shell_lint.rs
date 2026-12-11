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

use std::fmt;
use std::fs;
use std::path::Path;

use serde_json::Value;
use walkdir::WalkDir;
use yaml_rust2::{Yaml, YamlLoader};

use crate::cmd::{
    Program, TempEntryName, TempFileGuard, Tool, parse_repo_rel_path, run_output, run_stdin_tool,
};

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

#[verin::domain(bytes(1..=262_144))]
#[derive(Debug, Clone, PartialEq, Eq)]
struct ShellBlock(String);

#[verin::domain(bytes(1..=128), each_char(ascii_alphanumeric | '-' | '_' | ':'))]
#[derive(Debug, Clone, PartialEq, Eq)]
struct RecipeName(String);

#[verin::domain(bytes(1..=128), each_char(ascii_alphanumeric | '-' | '_'))]
#[derive(Debug, Clone, PartialEq, Eq)]
struct ThinRecipeName(String);

#[verin::domain(bytes(1..=256), printable_line)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct BlockLabel(String);

#[verin::domain(1..=10_000)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CheckedBlockCount(usize);

#[verin::closed_set]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ShellInterpreter {
    #[verin(wire = "sh")]
    Sh,
    #[verin(wire = "bash")]
    Bash,
    #[verin(wire = "dash")]
    Dash,
    #[verin(wire = "ash")]
    Ash,
    #[verin(wire = "ksh")]
    Ksh,
    #[verin(wire = "mksh")]
    Mksh,
    #[verin(wire = "zsh")]
    Zsh,
}

#[verin::closed_set]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WorkflowYamlKey {
    #[verin(wire = "defaults")]
    Defaults,
    #[verin(wire = "run")]
    Run,
    #[verin(wire = "shell")]
    Shell,
    #[verin(wire = "jobs")]
    Jobs,
    #[verin(wire = "steps")]
    Steps,
    #[verin(wire = "name")]
    Name,
}

#[verin::closed_set]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ShellLintTag {
    #[verin(wire = "script-attr")]
    ScriptAttr,
    #[verin(wire = "template")]
    Template,
    #[verin(wire = "shebang")]
    Shebang,
    #[verin(wire = "set-shell")]
    SetShell,
    #[verin(wire = "just-syntax")]
    JustSyntax,
    #[verin(wire = "workflow-yaml")]
    WorkflowYaml,
    #[verin(wire = "workflow-shell")]
    WorkflowShell,
    #[verin(wire = "shellcheck")]
    Shellcheck,
    #[verin(wire = "shfmt")]
    Shfmt,
    #[verin(wire = "io")]
    Io,
    #[verin(wire = "shell-lint")]
    ShellLint,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ShellLintViolation {
    tag: ShellLintTag,
    message: String,
}

impl ShellLintViolation {
    fn new(tag: ShellLintTag, message: String) -> Self {
        Self { tag, message }
    }
}

impl fmt::Display for ShellLintViolation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{}] {}", self.tag.as_str(), self.message)
    }
}

struct StrictShellSpec {
    interp: Vec<String>,
    shebang: String,
}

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

fn parse_set_shell_json(doc: &Value) -> Result<StrictShellSpec, String> {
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
    Ok(StrictShellSpec { interp: parts, shebang: format!("#!/usr/bin/env -S {joined}") })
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
    name: RecipeName,
    body: ShellBlock,
}

#[allow(clippy::too_many_lines)]
fn extract_justfile_recipes_json(
    doc: &Value,
    prefix: &str,
    strict_interp: &[String],
    expected_shebang: &str,
    errors: &mut Vec<ShellLintViolation>,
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
                            errors.push(ShellLintViolation::new(
                                ShellLintTag::ScriptAttr,
                                format!(
                                    "{label}: `[script]` interpreter `{effective:?}` does not match strict `set shell` (`{strict_interp:?}`)"
                                ),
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
                errors.push(ShellLintViolation::new(
                    ShellLintTag::Template,
                    format!(
                        "{label}: shebang/script recipe must not use `{{{{...}}}}` interpolation; use `[positional-arguments]` and positional parameters"
                    ),
                ));
            }

            let body = if is_shebang && !is_script_attr {
                let first = raw_lines.first().map_or("", String::as_str);
                if first != expected_shebang {
                    errors.push(ShellLintViolation::new(
                        ShellLintTag::Shebang,
                        format!("{label}: expected `{expected_shebang}`, found `{first}`"),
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

            let recipe_name = match RecipeName::try_new(full_name) {
                Ok(n) => n,
                Err(err) => {
                    errors.push(ShellLintViolation::new(
                        ShellLintTag::JustSyntax,
                        format!("{label}: invalid recipe name: {err}"),
                    ));
                    continue;
                }
            };
            match ShellBlock::try_new(body) {
                Ok(block) => blocks.push(RecipeBlock { name: recipe_name, body: block }),
                Err(err) => errors.push(ShellLintViolation::new(
                    ShellLintTag::ShellLint,
                    format!("{label}: shell block out of bounds: {err}"),
                )),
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
                Ok(spec) => {
                    blocks.extend(extract_justfile_recipes_json(
                        &modules[mod_name],
                        &sub_prefix,
                        &spec.interp,
                        &spec.shebang,
                        errors,
                    ));
                }
                Err(err) => {
                    errors.push(ShellLintViolation::new(
                        ShellLintTag::SetShell,
                        format!("justfile::{sub_prefix}: {err}"),
                    ));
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
    errors: &mut Vec<ShellLintViolation>,
) -> Vec<RecipeBlock> {
    let mut blocks = Vec::new();
    let mut saw_set_shell = false;
    let mut current_recipe: Option<ThinRecipeName> = None;
    let mut current_lines: Vec<String> = Vec::new();

    let flush = |name: &mut Option<ThinRecipeName>,
                 lines: &mut Vec<String>,
                 out: &mut Vec<RecipeBlock>,
                 errs: &mut Vec<ShellLintViolation>| {
        if let Some(thin_name) = name.take()
            && !lines.is_empty()
        {
            let mut body = String::from(expected_shebang);
            body.push('\n');
            for line in lines.drain(..) {
                body.push_str(&line);
                body.push('\n');
            }
            let raw_name = thin_name.into_inner();
            match (RecipeName::try_new(raw_name.clone()), ShellBlock::try_new(body)) {
                (Ok(recipe_name), Ok(block)) => {
                    out.push(RecipeBlock { name: recipe_name, body: block });
                }
                (Err(err), _) => errs.push(ShellLintViolation::new(
                    ShellLintTag::JustSyntax,
                    format!("justfile::{raw_name}: invalid recipe name: {err}"),
                )),
                (_, Err(err)) => errs.push(ShellLintViolation::new(
                    ShellLintTag::ShellLint,
                    format!("justfile::{raw_name}: shell block out of bounds: {err}"),
                )),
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
                errors.push(ShellLintViolation::new(
                    ShellLintTag::JustSyntax,
                    format!(
                        "justfile: line {line_no}: unexpected indented line outside a recipe body (requires `just` CLI)"
                    ),
                ));
                continue;
            }
            if trimmed.starts_with("#!") {
                errors.push(ShellLintViolation::new(
                    ShellLintTag::Shebang,
                    format!(
                        "justfile: line {line_no}: shebang recipe requires `just` CLI or migration to `xtask`"
                    ),
                ));
                continue;
            }
            if trimmed.contains("{{") {
                errors.push(ShellLintViolation::new(
                    ShellLintTag::Template,
                    format!(
                        "justfile: line {line_no}: template interpolation requires `just` CLI or positional arguments"
                    ),
                ));
                continue;
            }
            let cleaned =
                trimmed.strip_prefix('@').or_else(|| trimmed.strip_prefix('-')).unwrap_or(trimmed);
            current_lines.push(cleaned.to_owned());
            continue;
        }

        flush(&mut current_recipe, &mut current_lines, &mut blocks, errors);

        if trimmed.starts_with('#') {
            continue;
        }
        if trimmed.ends_with('\\') {
            errors.push(ShellLintViolation::new(
                ShellLintTag::JustSyntax,
                format!("justfile: line {line_no}: line continuation requires `just` CLI"),
            ));
            continue;
        }
        if trimmed == EXPECTED_SET_SHELL_LINE {
            if saw_set_shell {
                errors.push(ShellLintViolation::new(
                    ShellLintTag::SetShell,
                    format!("justfile: line {line_no}: duplicate `set shell` declaration"),
                ));
            }
            saw_set_shell = true;
            continue;
        }
        if trimmed.starts_with('[') {
            match contains_script_attr(trimmed) {
                Ok(true) => errors.push(ShellLintViolation::new(
                    ShellLintTag::ScriptAttr,
                    format!(
                        "justfile: line {line_no}: `[script]` recipe requires `just` CLI or migration to `xtask`"
                    ),
                )),
                Ok(false) => {}
                Err(msg) => errors.push(ShellLintViolation::new(
                    ShellLintTag::JustSyntax,
                    format!("justfile: line {line_no}: {msg}"),
                )),
            }
            continue;
        }
        if trimmed.starts_with("set ")
            || trimmed.starts_with("import")
            || trimmed.starts_with("mod ")
            || trimmed.starts_with("alias ")
            || trimmed.contains(":=")
        {
            errors.push(ShellLintViolation::new(
                ShellLintTag::JustSyntax,
                format!(
                    "justfile: line {line_no}: unsupported directive `{trimmed}` in thin justfile mode (requires `just` CLI)"
                ),
            ));
            continue;
        }
        if let Some((head, _)) = trimmed.split_once(':') {
            let name = head.split_whitespace().next().unwrap_or("");
            match ThinRecipeName::try_new(name.to_owned()) {
                Ok(valid) => current_recipe = Some(valid),
                Err(_) => errors.push(ShellLintViolation::new(
                    ShellLintTag::JustSyntax,
                    format!("justfile: line {line_no}: invalid recipe header `{trimmed}`"),
                )),
            }
        } else {
            errors.push(ShellLintViolation::new(
                ShellLintTag::JustSyntax,
                format!(
                    "justfile: line {line_no}: unrecognized top-level justfile line `{trimmed}`"
                ),
            ));
        }
    }
    flush(&mut current_recipe, &mut current_lines, &mut blocks, errors);

    if !saw_set_shell {
        errors.push(ShellLintViolation::new(
            ShellLintTag::SetShell,
            format!("justfile: missing exact `{EXPECTED_SET_SHELL_LINE}`"),
        ));
    }

    blocks
}

fn parse_shell_shebang(first_line: &str) -> Option<ShellInterpreter> {
    let rest = first_line.strip_prefix("#!")?;
    let mut tokens = rest.split_whitespace();
    let first = tokens.next()?;
    let first_base = first.rsplit('/').next().unwrap_or(first);
    let interp = if first_base == "env" {
        let cmd = tokens.find(|tok| !tok.starts_with('-') && !tok.contains('='))?;
        cmd.rsplit('/').next().unwrap_or(cmd)
    } else {
        first_base
    };
    ShellInterpreter::parse(interp).ok()
}

#[derive(Debug)]
struct WorkflowBlock {
    label: BlockLabel,
    body: ShellBlock,
}

fn yaml_get_ci<'a>(
    doc: &'a Yaml,
    key: WorkflowYamlKey,
    context: &str,
    errors: &mut Vec<ShellLintViolation>,
) -> Option<&'a Yaml> {
    let map = doc.as_hash()?;
    let key_str = key.as_str();
    let mut found: Option<&'a Yaml> = None;
    let mut count = 0_usize;
    for (k, v) in map {
        if let Some(s) = k.as_str()
            && s.eq_ignore_ascii_case(key_str)
        {
            count += 1;
            if found.is_none() {
                found = Some(v);
            }
        }
    }
    if count > 1 {
        errors.push(ShellLintViolation::new(
            ShellLintTag::WorkflowYaml,
            format!(
                "{context}: duplicate case-colliding YAML key `{key_str}` ({count} occurrences)"
            ),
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
    errors: &mut Vec<ShellLintViolation>,
) -> Vec<WorkflowBlock> {
    let mut blocks = Vec::new();
    let docs = match YamlLoader::load_from_str(yaml) {
        Ok(docs) => docs,
        Err(err) => {
            errors.push(ShellLintViolation::new(
                ShellLintTag::WorkflowYaml,
                format!("{path_label}: failed to parse YAML: {err}"),
            ));
            return blocks;
        }
    };
    let Some(root) = docs.first() else {
        errors.push(ShellLintViolation::new(
            ShellLintTag::WorkflowYaml,
            format!("{path_label}: empty YAML document"),
        ));
        return blocks;
    };
    if docs.len() != 1 || root.as_hash().is_none() {
        errors.push(ShellLintViolation::new(
            ShellLintTag::WorkflowYaml,
            format!("{path_label}: expected a single top-level YAML mapping"),
        ));
        return blocks;
    }

    let top_shell = yaml_get_ci(root, WorkflowYamlKey::Defaults, path_label, errors)
        .and_then(|d| yaml_get_ci(d, WorkflowYamlKey::Run, path_label, errors))
        .and_then(|r| yaml_get_ci(r, WorkflowYamlKey::Shell, path_label, errors));
    match top_shell.and_then(Yaml::as_str) {
        Some(val) if val == expected_workflow_shell => {}
        Some(val) => {
            errors.push(ShellLintViolation::new(
                ShellLintTag::WorkflowShell,
                format!(
                    "{path_label}: top-level `defaults.run.shell` is `{val}`, expected `{expected_workflow_shell}`"
                ),
            ));
        }
        None => {
            errors.push(ShellLintViolation::new(
                ShellLintTag::WorkflowShell,
                format!("{path_label}: missing top-level `defaults.run.shell: {expected_workflow_shell}`"),
            ));
        }
    }

    let Some(jobs_yaml) = yaml_get_ci(root, WorkflowYamlKey::Jobs, path_label, errors) else {
        return blocks;
    };
    let Some(jobs_map) = jobs_yaml.as_hash() else {
        errors.push(ShellLintViolation::new(
            ShellLintTag::WorkflowYaml,
            format!("{path_label}: `jobs` must be a YAML mapping"),
        ));
        return blocks;
    };

    for (job_key, job_val) in jobs_map {
        let job_name = job_key.as_str().unwrap_or("unnamed-job");
        let job_ctx = format!("{path_label}::{job_name}");

        if let Some(job_shell) = yaml_get_ci(job_val, WorkflowYamlKey::Defaults, &job_ctx, errors)
            .and_then(|d| yaml_get_ci(d, WorkflowYamlKey::Run, &job_ctx, errors))
            .and_then(|r| yaml_get_ci(r, WorkflowYamlKey::Shell, &job_ctx, errors))
        {
            match job_shell.as_str() {
                Some(val) if val == expected_workflow_shell => {}
                Some(val) => {
                    errors.push(ShellLintViolation::new(
                        ShellLintTag::WorkflowShell,
                        format!(
                            "{job_ctx}: forbidden job shell override `{val}` (must match `{expected_workflow_shell}`)"
                        ),
                    ));
                }
                None => {
                    errors.push(ShellLintViolation::new(
                        ShellLintTag::WorkflowShell,
                        format!("{job_ctx}: non-string job `defaults.run.shell` override"),
                    ));
                }
            }
        }

        let Some(steps_yaml) = yaml_get_ci(job_val, WorkflowYamlKey::Steps, &job_ctx, errors)
        else {
            continue;
        };
        let Some(steps) = steps_yaml.as_vec() else {
            errors.push(ShellLintViolation::new(
                ShellLintTag::WorkflowYaml,
                format!("{job_ctx}: `steps` must be a YAML sequence"),
            ));
            continue;
        };

        for (idx, step) in steps.iter().enumerate() {
            if step.as_hash().is_none() {
                errors.push(ShellLintViolation::new(
                    ShellLintTag::WorkflowYaml,
                    format!("{job_ctx}: step {} must be a YAML mapping", idx + 1),
                ));
                continue;
            }
            let step_name = yaml_get_ci(step, WorkflowYamlKey::Name, &job_ctx, errors)
                .and_then(Yaml::as_str)
                .map_or_else(|| format!("step-{}", idx + 1), str::to_owned);
            let raw_label = format!("{path_label}::{step_name}");

            if let Some(step_shell) = yaml_get_ci(step, WorkflowYamlKey::Shell, &raw_label, errors)
            {
                match step_shell.as_str() {
                    Some(val) if val == expected_workflow_shell => {}
                    Some(val) => {
                        errors.push(ShellLintViolation::new(
                            ShellLintTag::WorkflowShell,
                            format!(
                                "{raw_label}: forbidden step shell override `{val}` (must match `{expected_workflow_shell}`)"
                            ),
                        ));
                    }
                    None => {
                        errors.push(ShellLintViolation::new(
                            ShellLintTag::WorkflowShell,
                            format!("{raw_label}: non-string step `shell` override"),
                        ));
                    }
                }
            }

            if let Some(run_yaml) = yaml_get_ci(step, WorkflowYamlKey::Run, &raw_label, errors) {
                match run_yaml.as_str() {
                    Some(cmd) if !cmd.trim().is_empty() => {
                        let body = format!("{expected_shebang}\n{}\n", cmd.trim_end_matches('\n'));
                        match (BlockLabel::try_new(raw_label.clone()), ShellBlock::try_new(body)) {
                            (Ok(label), Ok(block)) => {
                                blocks.push(WorkflowBlock { label, body: block });
                            }
                            (Err(err), _) => errors.push(ShellLintViolation::new(
                                ShellLintTag::WorkflowYaml,
                                format!("{raw_label}: invalid step label: {err}"),
                            )),
                            (_, Err(err)) => errors.push(ShellLintViolation::new(
                                ShellLintTag::ShellLint,
                                format!("{raw_label}: shell block out of bounds: {err}"),
                            )),
                        }
                    }
                    Some(_) => {
                        errors.push(ShellLintViolation::new(
                            ShellLintTag::WorkflowShell,
                            format!("{raw_label}: empty `run:` command"),
                        ));
                    }
                    None => {
                        errors.push(ShellLintViolation::new(
                            ShellLintTag::WorkflowShell,
                            format!("{raw_label}: non-string `run:` value"),
                        ));
                    }
                }
            }
        }
    }

    blocks
}

fn check_script(label: &BlockLabel, content: &ShellBlock, errors: &mut Vec<ShellLintViolation>) {
    let label_str = label.as_inner();
    let body = content.as_inner();
    if let Err(err) = run_stdin_tool(
        Tool::Shellcheck,
        &["--enable=all", "--severity=style", "--shell=bash", "-"],
        body,
    ) {
        errors.push(ShellLintViolation::new(
            ShellLintTag::Shellcheck,
            format!("{label_str}:\n{err}"),
        ));
    }

    if let Err(err) = run_stdin_tool(
        Tool::Shfmt,
        &[
            "--binary-next-line",
            "--case-indent",
            "--diff",
            "--filename",
            label_str,
            "--indent",
            "4",
            "--language-dialect",
            "bash",
            "--simplify",
            "--space-redirects",
            "-",
        ],
        body,
    ) {
        errors.push(ShellLintViolation::new(ShellLintTag::Shfmt, format!("{label_str}:\n{err}")));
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
    if !nested_errs.iter().any(|e| {
        e.tag == ShellLintTag::WorkflowShell
            && e.message.contains("missing top-level `defaults.run.shell")
    }) {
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
    let override_count = adv_errs
        .iter()
        .filter(|e| {
            e.tag == ShellLintTag::WorkflowShell
                && e.message.contains("forbidden")
                && e.message.contains("shell override")
        })
        .count();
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
                                j_errs.iter().filter(|e| e.tag == ShellLintTag::Shebang).count();
                            let script_errs =
                                j_errs.iter().filter(|e| e.tag == ShellLintTag::ScriptAttr).count();
                            let tmpl_errs =
                                j_errs.iter().filter(|e| e.tag == ShellLintTag::Template).count();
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

    for (line, expected) in [
        ("#!/bin/sh", ShellInterpreter::Sh),
        ("#!/bin/sh -e", ShellInterpreter::Sh),
        ("#!/bin/sh ", ShellInterpreter::Sh),
        ("#!/usr/bin/env -S sh -eu", ShellInterpreter::Sh),
        ("#!/usr/bin/env bash", ShellInterpreter::Bash),
        ("#!/bin/dash", ShellInterpreter::Dash),
        ("#!/bin/ksh", ShellInterpreter::Ksh),
        ("#!/bin/zsh", ShellInterpreter::Zsh),
    ] {
        if parse_shell_shebang(line) != Some(expected) {
            failures.push(format!(
                "self-test `parse_shell_shebang` failed: expected {expected:?} for `{line}`"
            ));
        }
    }
    for should_skip in
        ["#!/usr/bin/env rust-script", "#!/usr/bin/env -S python3 -u", "not a shebang"]
    {
        if parse_shell_shebang(should_skip).is_some() {
            failures.push(format!(
                "self-test `parse_shell_shebang` failed: expected None for `{should_skip}`"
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
    let thin_script_errs = thin_errs.iter().filter(|e| e.tag == ShellLintTag::ScriptAttr).count();
    let thin_syntax_errs = thin_errs.iter().filter(|e| e.tag == ShellLintTag::JustSyntax).count();
    if thin_script_errs != 2 || thin_syntax_errs < 5 {
        failures.push(format!(
            "self-test `thin_justfile_fail_closed` failed: expected (2 script-attr, >=5 syntax), got ({thin_script_errs}, {thin_syntax_errs}): {thin_errs:?}"
        ));
    }
    if !thin_blocks.iter().any(|b| b.name.as_inner() == "ok") {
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
    if !mixed_errs.iter().any(|e| {
        e.tag == ShellLintTag::WorkflowShell && e.message.contains("forbidden step shell override")
    }) || mixed_blocks.len() != 1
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
    if !submod_errs
        .iter()
        .any(|e| e.tag == ShellLintTag::SetShell && e.message.starts_with("justfile::sub:"))
    {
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
            let spec = parse_set_shell_json(&doc)?;
            extract_justfile_recipes_json(&doc, "", &spec.interp, &spec.shebang, &mut errors)
        } else {
            let content = fs::read_to_string(&justfile_path)
                .map_err(|e| format!("failed to read justfile: {e}"))?;
            extract_thin_justfile_recipes(&content, &expected_shebang, &mut errors)
        };
        for recipe in &recipes {
            let raw_label = format!("justfile::{}", recipe.name.as_inner());
            match BlockLabel::try_new(raw_label.clone()) {
                Ok(label) => {
                    check_script(&label, &recipe.body, &mut errors);
                    checked_blocks += 1;
                }
                Err(err) => errors.push(ShellLintViolation::new(
                    ShellLintTag::JustSyntax,
                    format!("{raw_label}: invalid recipe block label: {err}"),
                )),
            }
        }
    }

    let scripts_dir = repo_root.join("scripts");
    if scripts_dir.exists() {
        let mut paths = Vec::new();
        for entry in WalkDir::new(&scripts_dir) {
            match entry {
                Ok(e) if e.file_type().is_file() => paths.push(e.into_path()),
                Ok(_) => {}
                Err(err) => errors.push(ShellLintViolation::new(
                    ShellLintTag::Io,
                    format!("failed walking scripts/: {err}"),
                )),
            }
        }
        paths.sort();
        for path in paths {
            let rel = match parse_repo_rel_path(repo_root, &path) {
                Ok(r) => r,
                Err(err) => {
                    errors.push(ShellLintViolation::new(ShellLintTag::Io, err));
                    continue;
                }
            };
            let label_str = rel.as_inner();
            let content = match fs::read_to_string(&path) {
                Ok(c) => c,
                Err(err) => {
                    errors.push(ShellLintViolation::new(
                        ShellLintTag::Io,
                        format!("{label_str}: failed to read file: {err}"),
                    ));
                    continue;
                }
            };
            let first_line = content.lines().next().unwrap_or("");
            if parse_shell_shebang(first_line).is_none() {
                continue;
            }
            if first_line != expected_shebang {
                errors.push(ShellLintViolation::new(
                    ShellLintTag::Shebang,
                    format!("{label_str}: expected `{expected_shebang}`, found `{first_line}`"),
                ));
            }
            match (BlockLabel::try_new(label_str.clone()), ShellBlock::try_new(content)) {
                (Ok(label), Ok(block)) => {
                    check_script(&label, &block, &mut errors);
                    checked_blocks += 1;
                }
                (Err(err), _) => errors.push(ShellLintViolation::new(
                    ShellLintTag::Io,
                    format!("{label_str}: invalid script label: {err}"),
                )),
                (_, Err(err)) => errors.push(ShellLintViolation::new(
                    ShellLintTag::ShellLint,
                    format!("{label_str}: shell script out of bounds: {err}"),
                )),
            }
        }
    }

    let workflows_dir = repo_root.join(".github/workflows");
    match fs::read_dir(&workflows_dir) {
        Err(err) => errors.push(ShellLintViolation::new(
            ShellLintTag::Io,
            format!("failed to read .github/workflows: {err}"),
        )),
        Ok(entries) => {
            let mut paths = Vec::new();
            for entry in entries {
                match entry {
                    Ok(e) => paths.push(e.path()),
                    Err(err) => {
                        errors.push(ShellLintViolation::new(
                            ShellLintTag::Io,
                            format!("failed reading .github/workflows entry: {err}"),
                        ));
                    }
                }
            }
            paths.sort();
            for path in paths {
                let ext = path.extension().and_then(|e| e.to_str());
                if !path.is_file() || !matches!(ext, Some("yml" | "yaml")) {
                    continue;
                }
                let rel = match parse_repo_rel_path(repo_root, &path) {
                    Ok(r) => r,
                    Err(err) => {
                        errors.push(ShellLintViolation::new(ShellLintTag::Io, err));
                        continue;
                    }
                };
                let path_label = rel.as_inner();
                let yaml = match fs::read_to_string(&path) {
                    Ok(y) => y,
                    Err(err) => {
                        errors.push(ShellLintViolation::new(
                            ShellLintTag::Io,
                            format!("{path_label}: failed to read workflow: {err}"),
                        ));
                        continue;
                    }
                };
                let blocks = extract_workflow_runs(
                    path_label,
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
    }

    if let Err(err) = crate::verify_justfile_parity(repo_root) {
        errors.push(ShellLintViolation::new(ShellLintTag::ShellLint, err));
    }

    let checked = match CheckedBlockCount::try_new(checked_blocks) {
        Ok(count) => Some(count),
        Err(err) => {
            errors.push(ShellLintViolation::new(
                ShellLintTag::ShellLint,
                format!("vacuous or excessive shell-lint run ({checked_blocks} blocks): {err}"),
            ));
            None
        }
    };

    if errors.is_empty() {
        println!(
            "shell-lint: {} shell blocks checked (shebang parity + shellcheck --enable=all + shfmt) — 0 violations",
            checked.map_or(0, |c| *c.as_inner())
        );
        Ok(())
    } else {
        let rendered: Vec<String> = errors.iter().map(ToString::to_string).collect();
        Err(format!(
            "{}\n\nshell-lint: FAILED with {} violation(s)",
            rendered.join("\n\n"),
            errors.len()
        ))
    }
}

#[cfg(test)]
mod tests {
    mod run_self_tests {
        use super::super::{
            STRICT_SHELL, has_just_cli, run_self_tests, strict_shebang, strict_workflow_shell,
        };

        #[test]
        fn workflow_and_shebang_self_tests_pass() {
            let strict: Vec<String> = STRICT_SHELL.iter().map(|s| (*s).to_owned()).collect();
            run_self_tests(&strict, &strict_shebang(), &strict_workflow_shell(), has_just_cli())
                .unwrap();
        }
    }

    mod extract_thin_justfile_recipes {
        use super::super::{ShellLintTag, extract_thin_justfile_recipes, strict_shebang};

        #[test]
        fn rejects_shebangs_and_missing_set_shell() {
            let mut errs = Vec::new();
            let bad = "foo:\n    #!/bin/sh\n    echo hi\n";
            drop(extract_thin_justfile_recipes(bad, &strict_shebang(), &mut errs));
            assert!(errs.iter().any(|e| e.tag == ShellLintTag::Shebang));
            assert!(errs.iter().any(|e| e.tag == ShellLintTag::SetShell));
        }
    }

    mod parse_shell_shebang {
        use super::super::{ShellInterpreter, parse_shell_shebang};

        #[test]
        fn recognizes_shell_interpreters_and_ignores_non_shell_shebangs() {
            assert_eq!(parse_shell_shebang("#!/usr/bin/env bash"), Some(ShellInterpreter::Bash));
            assert_eq!(parse_shell_shebang("#!/bin/sh"), Some(ShellInterpreter::Sh));
            assert_eq!(parse_shell_shebang("#!/usr/bin/env python3"), None);
            assert_eq!(parse_shell_shebang("echo hi"), None);
        }
    }

    mod shell_block {
        mod try_new {
            use super::super::super::ShellBlock;

            #[test]
            fn rejects_empty_and_oversized_blocks() {
                assert!(ShellBlock::try_new(String::new()).is_err());
                assert!(ShellBlock::try_new("a".repeat(262_145)).is_err());
                assert!(ShellBlock::try_new("echo ok\n".to_owned()).is_ok());
            }
        }
    }

    mod block_label {
        mod try_new {
            use super::super::super::BlockLabel;

            #[test]
            fn rejects_multiline_and_oversized_labels() {
                assert!(BlockLabel::try_new("bad\nlabel".to_owned()).is_err());
                assert!(BlockLabel::try_new("a".repeat(257)).is_err());
                assert!(BlockLabel::try_new("justfile::check".to_owned()).is_ok());
            }
        }
    }
}

#[cfg(test)]
mod proptests {
    mod run_self_tests {
        use proptest::prelude::*;

        use super::super::{
            STRICT_SHELL, has_just_cli, run_self_tests, strict_shebang, strict_workflow_shell,
        };

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 4,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn self_tests_pass_deterministically(_seed in 0u8..4u8) {
                let strict: Vec<String> = STRICT_SHELL.iter().map(|s| (*s).to_owned()).collect();
                prop_assert!(
                    run_self_tests(
                        &strict,
                        &strict_shebang(),
                        &strict_workflow_shell(),
                        has_just_cli(),
                    )
                    .is_ok()
                );
            }
        }
    }

    mod extract_thin_justfile_recipes {
        use proptest::prelude::*;

        use super::super::{ShellLintTag, extract_thin_justfile_recipes, strict_shebang};

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn flags_missing_set_shell_and_non_strict_shebang_for_any_recipe(
                name in "[a-z][a-z0-9_-]{0,16}",
            ) {
                let mut errs = Vec::new();
                let bad = format!("{name}:\n    #!/bin/sh\n    echo ok\n");
                drop(extract_thin_justfile_recipes(&bad, &strict_shebang(), &mut errs));
                prop_assert!(errs.iter().any(|e| e.tag == ShellLintTag::Shebang));
                prop_assert!(errs.iter().any(|e| e.tag == ShellLintTag::SetShell));
            }
        }
    }

    mod parse_shell_shebang {
        use proptest::prelude::*;

        use super::super::{ShellInterpreter, parse_shell_shebang};

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn parses_every_shell_interpreter_member(idx in 0usize..ShellInterpreter::members().len()) {
                let interp = ShellInterpreter::members()[idx];
                let direct = format!("#!/bin/{}", interp.as_str());
                let via_env = format!("#!/usr/bin/env -S {} -e", interp.as_str());
                prop_assert_eq!(parse_shell_shebang(&direct), Some(interp));
                prop_assert_eq!(parse_shell_shebang(&via_env), Some(interp));
            }
        }
    }

    mod shell_block {
        mod try_new {
            use proptest::prelude::*;

            use super::super::super::ShellBlock;

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn accepts_non_empty_bounded_blocks(script in "[a-zA-Z0-9 _./=\n-]{1,128}") {
                    let block = ShellBlock::try_new(script.clone()).unwrap();
                    prop_assert_eq!(block.as_inner(), &script);
                }
            }
        }
    }

    mod block_label {
        mod try_new {
            use proptest::prelude::*;

            use super::super::super::BlockLabel;

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn accepts_printable_single_line_labels_and_rejects_newlines(
                    left in "[a-zA-Z0-9_.:/-]{1,32}",
                    right in "[a-zA-Z0-9_.:/-]{1,32}",
                ) {
                    let good = format!("{left}::{right}");
                    prop_assert!(BlockLabel::try_new(good).is_ok());
                    let bad = format!("{left}\n{right}");
                    prop_assert!(BlockLabel::try_new(bad).is_err());
                }
            }
        }
    }
}
