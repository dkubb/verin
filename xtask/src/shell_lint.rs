//! Strict shell linter and formatter check for `justfile` recipes, any shell
//! scripts in `scripts/`, and GitHub Actions `run:` blocks in
//! `.github/workflows/*.yml` and `.github/actions/*/action.yml`:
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

use std::borrow::Cow;
use std::fmt;
use std::fs;
use std::path::Path;

use serde_json::Value;
use walkdir::WalkDir;
use yaml_rust2::{Yaml, YamlLoader};

use crate::cmd::{CommandRunner, Program, RepoRelPath, Tool, parse_repo_rel_path};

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

fn expected_set_shell_line() -> String {
    let quoted: Vec<String> = STRICT_SHELL
        .iter()
        .copied()
        .chain(std::iter::once("-c"))
        .map(|tok| format!("\"{tok}\""))
        .collect();
    format!("set shell := [{}]", quoted.join(", "))
}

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
    #[verin(wire = "runs")]
    Runs,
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

#[derive(Debug)]
enum ScriptLabel {
    Recipe(RecipeName),
    ThinRecipe(ThinRecipeName),
    Script(RepoRelPath),
    Workflow(BlockLabel),
}

impl ScriptLabel {
    fn render(&self) -> Cow<'_, str> {
        match self {
            Self::Recipe(name) => Cow::Owned(format!("justfile::{}", name.as_inner())),
            Self::ThinRecipe(name) => Cow::Owned(format!("justfile::{}", name.as_inner())),
            Self::Script(rel) => Cow::Borrowed(rel.as_inner()),
            Self::Workflow(label) => Cow::Borrowed(label.as_inner()),
        }
    }
}

#[derive(Debug)]
struct ScriptBlock {
    label: ScriptLabel,
    body: ShellBlock,
}

fn strict_shebang() -> String {
    format!("#!/usr/bin/env -S {}", STRICT_SHELL.join(" "))
}

fn strict_workflow_shell() -> String {
    format!("{} {{0}}", STRICT_SHELL.join(" "))
}

fn has_just_cli(runner: &mut impl CommandRunner) -> bool {
    runner
        .run_output(&Program::Tool(Tool::Just), &["--version"], &[], None)
        .is_ok_and(|out| out.success)
}

fn dump_justfile_json(path: &Path, runner: &mut impl CommandRunner) -> Result<Value, String> {
    let path_str = path.to_string_lossy();
    let output = runner
        .run_output(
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

fn verify_set_shell_json(doc: &Value) -> Result<(), String> {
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
    Ok(())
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

#[allow(clippy::too_many_lines)]
fn extract_justfile_recipes_json(
    doc: &Value,
    prefix: &str,
    strict_interp: &[String],
    expected_shebang: &str,
    errors: &mut Vec<ShellLintViolation>,
) -> Vec<ScriptBlock> {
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
            let Some((first_line, _)) = raw_lines.split_first() else {
                continue;
            };

            if is_shebang && has_interpolation {
                errors.push(ShellLintViolation::new(
                    ShellLintTag::Template,
                    format!(
                        "{label}: shebang/script recipe must not use `{{{{...}}}}` interpolation; use `[positional-arguments]` and positional parameters"
                    ),
                ));
            }

            let body = if is_shebang && !is_script_attr {
                if first_line != expected_shebang {
                    errors.push(ShellLintViolation::new(
                        ShellLintTag::Shebang,
                        format!("{label}: expected `{expected_shebang}`, found `{first_line}`"),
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
                Ok(block) => {
                    blocks
                        .push(ScriptBlock { label: ScriptLabel::Recipe(recipe_name), body: block });
                }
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
            if let Err(err) = verify_set_shell_json(&modules[mod_name]) {
                errors.push(ShellLintViolation::new(
                    ShellLintTag::SetShell,
                    format!("justfile::{sub_prefix}: {err}"),
                ));
            }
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
        let name = trimmed
            .split_once(|c: char| c == '(' || c == ':' || c.is_whitespace())
            .map_or(trimmed, |(head, _)| head);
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
) -> Vec<ScriptBlock> {
    let expected_set_shell = expected_set_shell_line();
    let mut blocks = Vec::new();
    let mut saw_set_shell = false;
    let mut current_recipe: Option<ThinRecipeName> = None;
    let mut current_lines: Vec<String> = Vec::new();

    let flush = |name: &mut Option<ThinRecipeName>,
                 lines: &mut Vec<String>,
                 out: &mut Vec<ScriptBlock>,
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
            match ShellBlock::try_new(body) {
                Ok(block) => {
                    out.push(ScriptBlock {
                        label: ScriptLabel::ThinRecipe(thin_name),
                        body: block,
                    });
                }
                Err(err) => errs.push(ShellLintViolation::new(
                    ShellLintTag::ShellLint,
                    format!("justfile::{}: shell block out of bounds: {err}", thin_name.as_inner()),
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
        if trimmed == expected_set_shell {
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
            format!("justfile: missing exact `{expected_set_shell}`"),
        ));
    }

    blocks
}

fn unquote(word: &str) -> &str {
    ['\'', '"']
        .into_iter()
        .find_map(|quote| word.strip_prefix(quote)?.strip_suffix(quote))
        .unwrap_or(word)
}

// Plain `env` receives words verbatim; only tokens after `-S` strip paired quotes.
fn env_command(args: &str) -> Option<&str> {
    let mut words = args.split_whitespace();
    let mut split = false;
    let mut options = true;
    loop {
        let mut word = words.next()?;
        if options
            && !split
            && let Some(attached) = word.strip_prefix("-S")
        {
            split = true;
            if attached.is_empty() {
                continue;
            }
            word = attached;
        }
        if split {
            word = unquote(word);
        }
        if word.contains('=') || (options && word == "--") {
            options = false;
        } else if options && word == "-u" {
            words.next()?;
        } else if !options || !word.starts_with('-') {
            return Some(word);
        }
    }
}

fn parse_shell_shebang(first_line: &str) -> Option<ShellInterpreter> {
    let rest = first_line.strip_prefix("#!")?.trim_start();
    let (first, args) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
    let mut interp = basename(first);
    if interp == "env" {
        interp = basename(env_command(args)?);
    }
    ShellInterpreter::parse(interp).ok()
}

fn basename(word: &str) -> &str {
    word.rsplit_once('/').map_or(word, |(_, base)| base)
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

fn parse_single_yaml_mapping(
    path_label: &str,
    yaml: &str,
    errors: &mut Vec<ShellLintViolation>,
) -> Option<Yaml> {
    let docs = match YamlLoader::load_from_str(yaml) {
        Ok(docs) => docs,
        Err(err) => {
            errors.push(ShellLintViolation::new(
                ShellLintTag::WorkflowYaml,
                format!("{path_label}: failed to parse YAML: {err}"),
            ));
            return None;
        }
    };
    let Some(root) = docs.first() else {
        errors.push(ShellLintViolation::new(
            ShellLintTag::WorkflowYaml,
            format!("{path_label}: empty YAML document"),
        ));
        return None;
    };
    if docs.len() != 1 || root.as_hash().is_none() {
        errors.push(ShellLintViolation::new(
            ShellLintTag::WorkflowYaml,
            format!("{path_label}: expected a single top-level YAML mapping"),
        ));
        return None;
    }
    Some(root.clone())
}

#[allow(clippy::too_many_arguments)]
fn extract_steps_runs(
    path_label: &str,
    ctx: &str,
    steps_yaml: &Yaml,
    expected_shebang: &str,
    expected_workflow_shell: &str,
    require_step_shell: bool,
    errors: &mut Vec<ShellLintViolation>,
    blocks: &mut Vec<ScriptBlock>,
) {
    let Some(steps) = steps_yaml.as_vec() else {
        errors.push(ShellLintViolation::new(
            ShellLintTag::WorkflowYaml,
            format!("{ctx}: `steps` must be a YAML sequence"),
        ));
        return;
    };

    for (idx, step) in steps.iter().enumerate() {
        if step.as_hash().is_none() {
            errors.push(ShellLintViolation::new(
                ShellLintTag::WorkflowYaml,
                format!("{ctx}: step {} must be a YAML mapping", idx + 1),
            ));
            continue;
        }
        let step_name = yaml_get_ci(step, WorkflowYamlKey::Name, ctx, errors)
            .and_then(Yaml::as_str)
            .map_or_else(|| format!("step-{}", idx + 1), str::to_owned);
        let raw_label = format!("{path_label}::{step_name}");
        let run_yaml = yaml_get_ci(step, WorkflowYamlKey::Run, &raw_label, errors);

        match yaml_get_ci(step, WorkflowYamlKey::Shell, &raw_label, errors) {
            Some(step_shell) => match step_shell.as_str() {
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
            },
            None if require_step_shell && run_yaml.is_some() => {
                errors.push(ShellLintViolation::new(
                    ShellLintTag::WorkflowShell,
                    format!("{raw_label}: missing step `shell: {expected_workflow_shell}`"),
                ));
            }
            None => {}
        }

        if let Some(run_yaml) = run_yaml {
            match run_yaml.as_str() {
                Some(cmd) if !cmd.trim().is_empty() => {
                    let body = format!("{expected_shebang}\n{}\n", cmd.trim_end_matches('\n'));
                    match (BlockLabel::try_new(raw_label.clone()), ShellBlock::try_new(body)) {
                        (Ok(label), Ok(block)) => {
                            blocks.push(ScriptBlock {
                                label: ScriptLabel::Workflow(label),
                                body: block,
                            });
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

fn extract_workflow_runs(
    path_label: &str,
    yaml: &str,
    expected_shebang: &str,
    expected_workflow_shell: &str,
    errors: &mut Vec<ShellLintViolation>,
) -> Vec<ScriptBlock> {
    let mut blocks = Vec::new();
    let Some(root) = parse_single_yaml_mapping(path_label, yaml, errors) else {
        return blocks;
    };

    let top_shell = yaml_get_ci(&root, WorkflowYamlKey::Defaults, path_label, errors)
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
                format!(
                    "{path_label}: missing top-level `defaults.run.shell: {expected_workflow_shell}`"
                ),
            ));
        }
    }

    let Some(jobs_yaml) = yaml_get_ci(&root, WorkflowYamlKey::Jobs, path_label, errors) else {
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

        if let Some(steps_yaml) = yaml_get_ci(job_val, WorkflowYamlKey::Steps, &job_ctx, errors) {
            extract_steps_runs(
                path_label,
                &job_ctx,
                steps_yaml,
                expected_shebang,
                expected_workflow_shell,
                false,
                errors,
                &mut blocks,
            );
        }
    }

    blocks
}

fn extract_composite_action_runs(
    path_label: &str,
    yaml: &str,
    expected_shebang: &str,
    expected_workflow_shell: &str,
    errors: &mut Vec<ShellLintViolation>,
) -> Vec<ScriptBlock> {
    let mut blocks = Vec::new();
    let Some(root) = parse_single_yaml_mapping(path_label, yaml, errors) else {
        return blocks;
    };
    let Some(runs_yaml) = yaml_get_ci(&root, WorkflowYamlKey::Runs, path_label, errors) else {
        return blocks;
    };
    if let Some(steps_yaml) = yaml_get_ci(runs_yaml, WorkflowYamlKey::Steps, path_label, errors) {
        extract_steps_runs(
            path_label,
            path_label,
            steps_yaml,
            expected_shebang,
            expected_workflow_shell,
            true,
            errors,
            &mut blocks,
        );
    }
    blocks
}

fn check_script(
    block: &ScriptBlock,
    checked_blocks: &mut usize,
    errors: &mut Vec<ShellLintViolation>,
    runner: &mut impl CommandRunner,
) {
    let label_cow = block.label.render();
    let label_str = label_cow.as_ref();
    let body = block.body.as_inner();
    if let Err(err) = runner.run_stdin_program(
        &Program::Tool(Tool::Shellcheck),
        &["--enable=all", "--severity=style", "--shell=bash", "-"],
        body,
    ) {
        errors.push(ShellLintViolation::new(
            ShellLintTag::Shellcheck,
            format!("{label_str}:\n{err}"),
        ));
    }

    if let Err(err) = runner.run_stdin_program(
        &Program::Tool(Tool::Shfmt),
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

    *checked_blocks += 1;
}

fn read_repo_file(
    repo_root: &Path,
    path: &Path,
    errors: &mut Vec<ShellLintViolation>,
) -> Option<(RepoRelPath, String)> {
    let rel = match parse_repo_rel_path(repo_root, path) {
        Ok(r) => r,
        Err(err) => {
            errors.push(ShellLintViolation::new(ShellLintTag::Io, err));
            return None;
        }
    };
    match fs::read_to_string(path) {
        Ok(content) => Some((rel, content)),
        Err(err) => {
            errors.push(ShellLintViolation::new(
                ShellLintTag::Io,
                format!("{}: failed to read file: {err}", rel.as_inner()),
            ));
            None
        }
    }
}

fn collect_sorted_files(
    walk: WalkDir,
    error_context: &str,
    errors: &mut Vec<ShellLintViolation>,
) -> Vec<std::path::PathBuf> {
    let mut paths = Vec::new();
    for entry in walk {
        match entry {
            Ok(e) if e.file_type().is_file() => paths.push(e.into_path()),
            Ok(_) => {}
            Err(err) => errors
                .push(ShellLintViolation::new(ShellLintTag::Io, format!("{error_context}: {err}"))),
        }
    }
    paths.sort();
    paths
}

/// Runs shellcheck, shfmt, and strict-shell parity checks across `justfile`,
/// `scripts/` (if present), `.github/workflows/*.yml`, and
/// `.github/actions/*/action.yml` (if present).
#[allow(clippy::too_many_lines)]
pub fn run(repo_root: &Path, runner: &mut impl CommandRunner) -> Result<(), String> {
    let strict_interp: Vec<String> = STRICT_SHELL.iter().map(|s| (*s).to_owned()).collect();
    let expected_shebang = strict_shebang();
    let expected_workflow_shell = strict_workflow_shell();
    let use_just = has_just_cli(runner);

    let mut errors = Vec::new();
    let mut checked_blocks = 0_usize;

    let justfile_path = repo_root.join("justfile");
    if justfile_path.exists() {
        let recipes = if use_just {
            let doc = dump_justfile_json(&justfile_path, runner)?;
            verify_set_shell_json(&doc)?;
            extract_justfile_recipes_json(&doc, "", &strict_interp, &expected_shebang, &mut errors)
        } else {
            let content = fs::read_to_string(&justfile_path)
                .map_err(|e| format!("failed to read justfile: {e}"))?;
            extract_thin_justfile_recipes(&content, &expected_shebang, &mut errors)
        };
        for recipe in &recipes {
            check_script(recipe, &mut checked_blocks, &mut errors, runner);
        }
    }

    let scripts_dir = repo_root.join("scripts");
    if scripts_dir.exists() {
        for path in
            collect_sorted_files(WalkDir::new(&scripts_dir), "failed walking scripts/", &mut errors)
        {
            let Some((rel, content)) = read_repo_file(repo_root, &path, &mut errors) else {
                continue;
            };
            let first_line = content.lines().next().unwrap_or("");
            if parse_shell_shebang(first_line).is_none() {
                continue;
            }
            if first_line != expected_shebang {
                errors.push(ShellLintViolation::new(
                    ShellLintTag::Shebang,
                    format!(
                        "{}: expected `{expected_shebang}`, found `{first_line}`",
                        rel.as_inner()
                    ),
                ));
            }
            match ShellBlock::try_new(content) {
                Ok(body) => {
                    let block = ScriptBlock { label: ScriptLabel::Script(rel), body };
                    check_script(&block, &mut checked_blocks, &mut errors, runner);
                }
                Err(err) => errors.push(ShellLintViolation::new(
                    ShellLintTag::ShellLint,
                    format!("{}: shell script out of bounds: {err}", rel.as_inner()),
                )),
            }
        }
    }

    let workflows_dir = repo_root.join(".github/workflows");
    for path in collect_sorted_files(
        WalkDir::new(&workflows_dir).max_depth(1),
        "failed to read .github/workflows",
        &mut errors,
    ) {
        let ext = path.extension().and_then(|e| e.to_str());
        if !matches!(ext, Some("yml" | "yaml")) {
            continue;
        }
        let Some((rel, yaml)) = read_repo_file(repo_root, &path, &mut errors) else {
            continue;
        };
        let blocks = extract_workflow_runs(
            rel.as_inner(),
            &yaml,
            &expected_shebang,
            &expected_workflow_shell,
            &mut errors,
        );
        for block in &blocks {
            check_script(block, &mut checked_blocks, &mut errors, runner);
        }
    }

    let actions_dir = repo_root.join(".github/actions");
    if actions_dir.exists() {
        for path in collect_sorted_files(
            WalkDir::new(&actions_dir).max_depth(2),
            "failed to read .github/actions",
            &mut errors,
        ) {
            let name = path.file_name().and_then(|n| n.to_str());
            if !matches!(name, Some("action.yml" | "action.yaml")) {
                continue;
            }
            let Some((rel, yaml)) = read_repo_file(repo_root, &path, &mut errors) else {
                continue;
            };
            let blocks = extract_composite_action_runs(
                rel.as_inner(),
                &yaml,
                &expected_shebang,
                &expected_workflow_shell,
                &mut errors,
            );
            for block in &blocks {
                check_script(block, &mut checked_blocks, &mut errors, runner);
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

    if let Some(count) = checked
        && errors.is_empty()
    {
        println!(
            "shell-lint: {} shell blocks checked (shebang parity + shellcheck --enable=all + shfmt) — 0 violations",
            count.as_inner()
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
fn check_env_split(value: &str) {
    let expected = ShellInterpreter::parse(value).unwrap();
    for args in [
        format!("-S {value}"),
        format!("-S '{value}'"),
        format!("-S \"{value}\""),
        format!("-S{value}"),
        format!("-S -u X {value}"),
        format!("-S -uX {value}"),
        format!("X=1 {value}"),
        format!("-S X=1 Y=2 {value}"),
        format!("-S X=1 /bin/{value}"),
        format!("-S -u X '/bin/{value}' -e"),
        format!("-S '-u' X {value}"),
        format!("-- {value}"),
        format!("-S -u X -- Y=1 {value}"),
        format!("-S \"-uX\" 'X=1' \"{value}\""),
        format!("-i -S '{value}'"),
        format!("-u X {value}"),
    ] {
        assert_eq!(
            parse_shell_shebang(&format!("#!/usr/bin/env {args}")),
            Some(expected),
            "{args}"
        );
    }
    let quoted = format!("'{value}'");
    let double_quoted = format!("\"{value}\"");
    for args in [
        "",
        "ruby",
        &quoted,
        &double_quoted,
        "-S '-u' bash ruby",
        "-S -- -u X bash",
        "-S X=1 -u NAME bash",
        "-S X=1 -- bash",
        "-S 'X=1' -i bash",
        "X=1 -Sbash",
        "-- -S bash",
        "-S -u bash ruby",
        "-S -u bash",
        "-S 'bash",
        "-S ''",
        "-S ruby bash",
        "-S -u",
        "-S",
    ] {
        assert_eq!(parse_shell_shebang(&format!("#!/usr/bin/env {args}")), None, "{args}");
    }
}

#[cfg(test)]
mod tests {
    mod run {
        use std::fs;
        use std::os::unix::fs::PermissionsExt as _;

        use serde_json::json;

        use super::super::{STRICT_SHELL, expected_set_shell_line, run};
        use crate::cmd::CommandOutput;
        use crate::cmd::test_support::{FakeRunner, create_valid_fixture_repo, write_file};

        fn strict_shebang_literal() -> String {
            format!("#!/usr/bin/env -S {}", STRICT_SHELL.join(" "))
        }

        fn strict_workflow_shell_literal() -> String {
            format!("{} {{0}}", STRICT_SHELL.join(" "))
        }

        fn strict_shell_json() -> serde_json::Value {
            let mut args: Vec<&str> = STRICT_SHELL[1..].to_vec();
            args.push("-c");
            json!({ "command": STRICT_SHELL[0], "arguments": args })
        }

        fn runner_no_just() -> FakeRunner {
            let mut r = FakeRunner::default();
            r.push_output(Ok(CommandOutput {
                success: false,
                stdout: String::new(),
                stderr: String::new(),
            }));
            r
        }

        fn runner_with_just_json(doc: &serde_json::Value) -> FakeRunner {
            let mut r = FakeRunner::default();
            r.push_output(Ok(CommandOutput {
                success: true,
                stdout: "just 1.40.0\n".to_owned(),
                stderr: String::new(),
            }));
            r.push_output(Ok(CommandOutput {
                success: true,
                stdout: doc.to_string(),
                stderr: String::new(),
            }));
            r
        }

        #[test]
        fn env_split() {
            crate::shell_lint::check_env_split("bash");
        }

        #[test]
        fn passes_in_thin_and_json_modes_with_scripts_and_all_valid_yaml_forms() {
            let repo = create_valid_fixture_repo("verin_sl_ok");
            let shebang = strict_shebang_literal();
            let wf_shell = strict_workflow_shell_literal();

            // Clean shell script, non-shell script, and empty script under scripts/.
            write_file(repo.path(), "scripts/ok.sh", &format!("{shebang}\necho ok\n"));
            write_file(repo.path(), "scripts/tool.rs", "#!/usr/bin/env rust-script\nfn main(){}\n");
            write_file(repo.path(), "scripts/empty.txt", "");
            write_file(repo.path(), ".github/workflows/README.md", "ignored\n");
            fs::create_dir_all(repo.path().join(".github/workflows/subdir.yml")).unwrap();
            write_file(
                repo.path(),
                "justfile",
                &crate::valid_justfile_text().replacen(
                    "check:\n",
                    "[doc(\"a, script \"), doc(x, script, y), doc(\")\", y, script, z)]\ncheck:\n",
                    1,
                ),
            );
            write_file(
                repo.path(),
                ".github/workflows/ci.yml",
                &format!(
                    concat!(
                        "name: Valid\n",
                        "defaults:\n  run:\n    shell: {wf_shell}\n",
                        "jobs:\n",
                        "  build:\n",
                        "    defaults:\n      run:\n        shell: {wf_shell}\n",
                        "    steps:\n",
                        "      - name: LitPlus\n        shell: {wf_shell}\n        run: |+\n          echo one\n",
                        "      - name: Folded\n        run: >\n          echo\n          two\n",
                        "      - name: ActionWithShell\n        uses: example/action@deadbeef\n        with:\n          shell: sh\n",
                        "      - run: echo unnamed\n",
                        "  no_steps:\n",
                        "    uses: org/repo/.github/workflows/reusable.yml@main\n",
                    ),
                    wf_shell = wf_shell,
                ),
            );

            // Thin mode (no `just`).
            let mut thin_r = runner_no_just();
            run(repo.path(), &mut thin_r).unwrap();
            assert!(
                thin_r.stdin_calls.iter().any(|c| c.args.contains(&"scripts/ok.sh".to_owned()))
            );
            assert!(thin_r.stdin_calls.iter().any(|c| c.stdin_data.starts_with(&shebang)));
            assert!(thin_r.stdin_calls.iter().any(|c| c.stdin_data.ends_with("echo one\n")));
            assert!(thin_r.stdin_calls.iter().any(|c| c.stdin_data.ends_with("echo two\n")));

            // JSON mode (`just --dump`) with valid shebang, [script], @/- prefixes, empty body,
            // non-script attr, and nested submodule with valid set shell.
            let doc = json!({
                "settings": {
                    "shell": strict_shell_json(),
                    "script_interpreter": { "command": STRICT_SHELL[0], "arguments": &STRICT_SHELL[1..] }
                },
                "recipes": {
                    "at-cmd": { "body": [["@echo a"], ["-echo b"]], "shebang": false, "attributes": ["private", { "doc": "hi" }] },
                    "no-attrs": { "body": [["echo na"]], "shebang": false },
                    "shebang-ok": { "body": [[&shebang], ["echo sb"]], "shebang": true, "attributes": [] },
                    "script-default": { "body": [["echo sd"]], "shebang": true, "attributes": [{ "script": null }] },
                    "script-explicit": {
                        "body": [["echo se"]],
                        "shebang": false,
                        "attributes": [{ "script": { "command": STRICT_SHELL[0], "arguments": &STRICT_SHELL[1..] } }]
                    },
                    "empty-body": { "body": [], "shebang": false, "attributes": [] },
                    "no-body": { "shebang": false, "attributes": [] }
                },
                "modules": {
                    "empty_mod": { "settings": { "shell": strict_shell_json() } },
                    "sub": {
                        "settings": { "shell": strict_shell_json() },
                        "recipes": {
                            "nested": { "body": [["echo sub"]], "shebang": false, "attributes": [] }
                        },
                        "modules": {
                            "deep": {
                                "settings": { "shell": strict_shell_json() },
                                "recipes": {
                                    "leaf": { "body": [["echo deep"]], "shebang": false, "attributes": [] }
                                },
                                "modules": {}
                            }
                        }
                    }
                }
            });
            let mut json_r = runner_with_just_json(&doc);
            run(repo.path(), &mut json_r).unwrap();
            assert!(
                json_r
                    .stdin_calls
                    .iter()
                    .any(|c| c.args.contains(&"justfile::sub::deep::leaf".to_owned()))
            );
            assert!(json_r.stdin_calls.iter().any(|c| c.stdin_data.contains("echo a\necho b\n")));
        }

        #[test]
        fn rejects_just_dump_and_set_shell_and_json_recipe_violations() {
            let repo = create_valid_fixture_repo("verin_sl_json_err");

            // `just --dump` spawn error, non-zero exit, invalid JSON.
            let mut spawn_err = FakeRunner::default();
            spawn_err.push_output(Ok(CommandOutput {
                success: true,
                stdout: "just\n".to_owned(),
                stderr: String::new(),
            }));
            spawn_err.push_output(Err("boom".to_owned()));
            assert!(
                run(repo.path(), &mut spawn_err)
                    .unwrap_err()
                    .contains("failed to run `just --dump`")
            );

            let mut dump_fail = FakeRunner::default();
            dump_fail.push_output(Ok(CommandOutput {
                success: true,
                stdout: "just\n".to_owned(),
                stderr: String::new(),
            }));
            dump_fail.push_output(Ok(CommandOutput {
                success: false,
                stdout: String::new(),
                stderr: "bad syntax\n".to_owned(),
            }));
            assert!(run(repo.path(), &mut dump_fail).unwrap_err().contains("`just --dump` failed"));

            let mut bad_json = FakeRunner::default();
            bad_json.push_output(Ok(CommandOutput {
                success: true,
                stdout: "just\n".to_owned(),
                stderr: String::new(),
            }));
            bad_json.push_output(Ok(CommandOutput {
                success: true,
                stdout: "{not json".to_owned(),
                stderr: String::new(),
            }));
            assert!(
                run(repo.path(), &mut bad_json)
                    .unwrap_err()
                    .contains("failed to parse `just --dump` JSON")
            );

            // Bad `set shell` variants.
            for (doc, needle) in [
                (json!({ "settings": {} }), "missing `set shell"),
                (json!({ "settings": { "shell": { "arguments": ["-c"] } } }), "missing command"),
                (json!({ "settings": { "shell": { "command": "bash" } } }), "missing arguments"),
                (
                    json!({ "settings": { "shell": { "command": "bash", "arguments": [123, "-c"] } } }),
                    "non-string token",
                ),
                (
                    json!({ "settings": { "shell": { "command": "bash", "arguments": ["-e"] } } }),
                    "end with `\"-c\"`",
                ),
                (
                    json!({ "settings": { "shell": { "command": "sh", "arguments": ["-c"] } } }),
                    "does not match canonical strict shell",
                ),
            ] {
                let mut r = runner_with_just_json(&doc);
                assert!(run(repo.path(), &mut r).unwrap_err().contains(needle));
            }
        }

        #[test]
        fn rejects_json_recipe_and_submodule_violations() {
            let repo = create_valid_fixture_repo("verin_sl_json_rec");
            let huge = "a".repeat(262_200);
            let bad_recipes = json!({
                "settings": { "shell": strict_shell_json() },
                "recipes": {
                    "weak-script": {
                        "body": [["echo 1"]],
                        "shebang": false,
                        "attributes": [{ "script": { "command": "sh", "arguments": [] } }]
                    },
                    "script-bad-spec": {
                        "body": [["echo 2"]],
                        "shebang": false,
                        "attributes": [{ "script": { "command": "sh", "arguments": [1] } }]
                    },
                    "script-no-args": {
                        "body": [["echo 3"]],
                        "shebang": false,
                        "attributes": [{ "script": { "command": "sh" } }]
                    },
                    "script-non-obj": {
                        "body": [["echo 5"]],
                        "shebang": false,
                        "attributes": [{ "script": 42 }]
                    },
                    "script-no-cmd": {
                        "body": [["echo 6"]],
                        "shebang": false,
                        "attributes": [{ "script": {} }]
                    },
                    "script-bad-cmd": {
                        "body": [["echo 7"]],
                        "shebang": false,
                        "attributes": [{ "script": { "command": 42 } }]
                    },
                    "shebang-interp": {
                        "body": [["#!/bin/sh"], ["echo ", ["arg"]], 99],
                        "shebang": true,
                        "attributes": []
                    },
                    "bad name!": { "body": [["echo 4"]], "shebang": false, "attributes": [] },
                    "too-big": { "body": [[huge]], "shebang": false, "attributes": [] }
                },
                "modules": {
                    "weakmod": {
                        "settings": { "shell": null },
                        "recipes": { "r": { "body": [["echo w"]], "shebang": false, "attributes": [] } },
                        "modules": {}
                    }
                }
            });
            let mut r = runner_with_just_json(&bad_recipes);
            let err = run(repo.path(), &mut r).unwrap_err();
            assert!(err.contains("[script-attr]"));
            assert!(err.contains("[template]"));
            assert!(err.contains("[shebang]"));
            assert!(err.contains("invalid recipe name"));
            assert!(err.contains("shell block out of bounds"));
            assert!(err.contains("[set-shell] justfile::weakmod:"));
        }

        #[test]
        fn rejects_thin_justfile_scripts_workflow_and_tool_violations() {
            // Thin justfile violations (every single rule + line numbers).
            let repo = create_valid_fixture_repo("verin_sl_thin");
            let big = "a".repeat(262_200);
            let bad_thin = format!(
                concat!(
                    "    orphan_indent\n",
                    "{set_shell}\n",
                    "{set_shell}\n",
                    "# comment\n",
                    "set positional-arguments\n",
                    "import \"x.just\"\n",
                    "mod sub\n",
                    "alias a := b\n",
                    "x := \"1\"\n",
                    "cont \\\n",
                    "[unclosed\n",
                    "[private, doc(\"(\"), script(\"sh\")]\n",
                    "[script:foo]\n",
                    "[script foo]\n",
                    "[private, doc(\"ok\")]\n",
                    "empty_rec:\n",
                    "bad_rec:\n",
                    "    #!/bin/sh\n",
                    "\techo {{{{arg}}}}\n",
                    "    @echo at\n",
                    "    -echo dash\n",
                    "big_rec:\n",
                    "    {big}\n",
                    "bad!name:\n",
                    "unrecognized_line\n",
                ),
                set_shell = expected_set_shell_line(),
                big = big,
            );
            write_file(repo.path(), "justfile", &bad_thin);
            let mut r1 = runner_no_just();
            let e1 = run(repo.path(), &mut r1).unwrap_err();
            for needle in [
                "line 1: unexpected indented line",
                "line 3: duplicate `set shell`",
                "unsupported directive `set positional-arguments`",
                "unsupported directive `import",
                "unsupported directive `mod sub`",
                "unsupported directive `alias a := b`",
                "unsupported directive `x := \"1\"`",
                "line continuation",
                "unclosed or multi-line attribute",
                "line 12: `[script]`",
                "line 13: `[script]`",
                "line 14: `[script]`",
                "[shebang]",
                "[template]",
                "shell block out of bounds",
                "invalid recipe header",
                "unrecognized top-level justfile line",
            ] {
                assert!(e1.contains(needle), "missing `{needle}` in:\n{e1}");
            }

            // Missing set shell + missing justfile + unreadable justfile + vacuous 0 blocks.
            let repo_empty = create_valid_fixture_repo("verin_sl_empty");
            write_file(repo_empty.path(), "justfile", "ok:\n    echo ok\n");
            let mut r_noshell = runner_no_just();
            assert!(run(repo_empty.path(), &mut r_noshell).unwrap_err().contains("missing exact"));

            fs::remove_file(repo_empty.path().join("justfile")).unwrap();
            fs::remove_dir_all(repo_empty.path().join(".github/workflows")).unwrap();
            let mut r_vac = runner_no_just();
            let e_vac = run(repo_empty.path(), &mut r_vac).unwrap_err();
            assert!(e_vac.contains("failed to read .github/workflows"));
            assert!(e_vac.contains("vacuous or excessive shell-lint run (0 blocks)"));

            fs::create_dir_all(repo_empty.path().join("justfile")).unwrap();
            let mut r_jdir = runner_no_just();
            assert!(
                run(repo_empty.path(), &mut r_jdir)
                    .unwrap_err()
                    .contains("failed to read justfile")
            );
        }

        #[test]
        fn rejects_script_shebang_io_and_tool_violations() {
            let repo_sc = create_valid_fixture_repo("verin_sl_sc");
            write_file(repo_sc.path(), "scripts/a.sh", "#!/bin/sh\necho a\n");
            write_file(repo_sc.path(), "scripts/b.sh", "#!bash\necho b\n");
            write_file(
                repo_sc.path(),
                "scripts/c.sh",
                "#!/usr/bin/env -S FOO=1 /bin/dash\necho c\n",
            );
            write_file(repo_sc.path(), "scripts/d.sh", "#!/usr/bin/env zsh\necho d\n");
            write_file(repo_sc.path(), "scripts/e.sh", "#!\necho e\n");
            write_file(repo_sc.path(), "scripts/f.sh", "#!/usr/bin/env -S\necho f\n");
            write_file(
                repo_sc.path(),
                "scripts/big.sh",
                &format!("{}\n{}\n", strict_shebang_literal(), "a".repeat(262_200)),
            );
            let long_sc =
                format!("scripts/{}/{}/{}.sh", "a".repeat(200), "b".repeat(200), "c".repeat(120));
            write_file(repo_sc.path(), &long_sc, "#!/bin/sh\necho x\n");
            let unreadable_sc = repo_sc.path().join("scripts/unreadable.sh");
            fs::write(&unreadable_sc, "#!/bin/sh\n").unwrap();
            fs::set_permissions(&unreadable_sc, fs::Permissions::from_mode(0o000)).unwrap();
            let locked_sc = repo_sc.path().join("scripts/locked_dir");
            fs::create_dir_all(&locked_sc).unwrap();
            fs::set_permissions(&locked_sc, fs::Permissions::from_mode(0o000)).unwrap();

            let mut r_sc = runner_no_just();
            r_sc.push_stdin(Err("sc_err".to_owned()));
            r_sc.push_stdin(Err("shfmt_err".to_owned()));
            let e_sc = run(repo_sc.path(), &mut r_sc).unwrap_err();
            fs::set_permissions(&unreadable_sc, fs::Permissions::from_mode(0o644)).unwrap();
            fs::set_permissions(&locked_sc, fs::Permissions::from_mode(0o755)).unwrap();
            for needle in [
                "[shebang] scripts/a.sh",
                "[shebang] scripts/b.sh",
                "[shebang] scripts/c.sh",
                "[shebang] scripts/d.sh",
                "shell script out of bounds",
                "invalid repository-relative path",
                "failed to read file",
                "failed walking scripts/",
                "[shellcheck]",
                "[shfmt]",
            ] {
                assert!(e_sc.contains(needle), "missing `{needle}` in:\n{e_sc}");
            }
            assert!(!e_sc.contains("scripts/e.sh") && !e_sc.contains("scripts/f.sh"));
        }

        #[test]
        fn rejects_workflow_yaml_and_shell_override_violations() {
            let repo_wf = create_valid_fixture_repo("verin_sl_wf");
            let wf_shell = strict_workflow_shell_literal();
            write_file(repo_wf.path(), ".github/workflows/01_bad.yml", ":\n  - [unclosed");
            write_file(repo_wf.path(), ".github/workflows/02_empty.yml", "");
            write_file(repo_wf.path(), ".github/workflows/03_multi.yml", "---\na: 1\n---\nb: 2\n");
            write_file(repo_wf.path(), ".github/workflows/04_seq.yml", "- a\n- b\n");
            write_file(
                repo_wf.path(),
                ".github/workflows/05_bad_top.yml",
                "defaults:\n  run:\n    shell: sh\n",
            );
            write_file(
                repo_wf.path(),
                ".github/workflows/06_no_top.yml",
                "defaults: 42\n99: non_str_key\njobs: not_a_map\n",
            );
            write_file(
                repo_wf.path(),
                ".github/workflows/07_adv.yaml",
                &format!(
                    concat!(
                        "defaults:\n  run:\n    shell: {wf_shell}\n",
                        "jobs:\n",
                        "  123:\n    steps: not_a_seq\n",
                        "  j_bad_job:\n    defaults:\n      run:\n        shell: sh\n        Shell: sh\n    steps:\n      - not_a_map\n",
                        "  j_non_str:\n    defaults:\n      run:\n        shell: 42\n    steps:\n",
                        "      - name: BadStep\n        shell: sh\n        run: echo 1\n",
                        "      - name: NonStrShell\n        shell: 42\n        run: \"   \"\n",
                        "      - name: NonStrRun\n        run: 42\n",
                        "      - name: \"bad\\nlabel\"\n        run: echo 2\n",
                        "      - name: BigRun\n        run: {big}\n",
                    ),
                    wf_shell = wf_shell,
                    big = "x".repeat(262_200),
                ),
            );
            let unreadable_wf = repo_wf.path().join(".github/workflows/08_unreadable.yml");
            fs::write(&unreadable_wf, "a: 1\n").unwrap();
            fs::set_permissions(&unreadable_wf, fs::Permissions::from_mode(0o000)).unwrap();
            write_file(repo_wf.path(), ".github/actions/bad_yaml/action.yml", ":\n  - [");
            write_file(
                repo_wf.path(),
                ".github/actions/no_shell/action.yaml",
                "name: MissingShell\nruns:\n  using: composite\n  steps:\n    - name: Missing\n      run: echo bad\n",
            );
            let unreadable_act = repo_wf.path().join(".github/actions/unr/action.yml");
            fs::create_dir_all(unreadable_act.parent().unwrap()).unwrap();
            fs::write(&unreadable_act, "name: Unr\n").unwrap();
            fs::set_permissions(&unreadable_act, fs::Permissions::from_mode(0o000)).unwrap();
            let mut r_wf = runner_no_just();
            let e_wf = run(repo_wf.path(), &mut r_wf).unwrap_err();
            fs::set_permissions(&unreadable_wf, fs::Permissions::from_mode(0o644)).unwrap();
            fs::set_permissions(&unreadable_act, fs::Permissions::from_mode(0o644)).unwrap();
            for needle in [
                "failed to parse YAML",
                "empty YAML document",
                "single top-level YAML mapping",
                "top-level `defaults.run.shell` is `sh`",
                "missing top-level `defaults.run.shell",
                "missing step `shell:",
                "`jobs` must be a YAML mapping",
                "`steps` must be a YAML sequence",
                "duplicate case-colliding YAML key",
                "forbidden job shell override",
                "non-string job `defaults.run.shell`",
                "must be a YAML mapping",
                "forbidden step shell override",
                "non-string step `shell`",
                "empty `run:` command",
                "non-string `run:` value",
                "invalid step label",
                "shell block out of bounds",
                "failed to read file",
            ] {
                assert!(e_wf.contains(needle), "missing `{needle}` in:\n{e_wf}");
            }
        }

        #[test]
        fn verifies_composite_actions_under_github_actions() {
            let repo = create_valid_fixture_repo("verin_sl_act");
            let wf_shell = strict_workflow_shell_literal();
            write_file(repo.path(), ".github/actions/README.md", "ignored\n");
            write_file(
                repo.path(),
                ".github/actions/ok/action.yml",
                &format!(
                    "name: Ok\nruns:\n  using: composite\n  steps:\n    - name: RunOk\n      shell: {wf_shell}\n      run: echo comp\n    - name: UseStep\n      uses: actions/cache@v6.1.0\n",
                ),
            );
            write_file(
                repo.path(),
                ".github/actions/node/action.yaml",
                "name: Node\nruns:\n  using: node20\n  main: index.js\n",
            );
            write_file(repo.path(), ".github/actions/noruns/action.yml", "name: NoRuns\n");
            let mut r = runner_no_just();
            run(repo.path(), &mut r).unwrap();
            assert!(
                r.stdin_calls
                    .iter()
                    .any(|c| c.args.contains(&".github/actions/ok/action.yml::RunOk".to_owned()))
            );
        }
    }
}

#[cfg(test)]
mod proptests {
    mod run {
        use std::fs;
        use std::os::unix::fs::PermissionsExt as _;

        use proptest::prelude::*;
        use serde_json::json;

        use super::super::{STRICT_SHELL, ShellInterpreter, expected_set_shell_line, run};
        use crate::cmd::CommandOutput;
        use crate::cmd::test_support::{FakeRunner, create_valid_fixture_repo, write_file};

        fn strict_shebang_literal() -> String {
            format!("#!/usr/bin/env -S {}", STRICT_SHELL.join(" "))
        }

        fn strict_workflow_shell_literal() -> String {
            format!("{} {{0}}", STRICT_SHELL.join(" "))
        }

        fn strict_shell_json() -> serde_json::Value {
            let mut args: Vec<&str> = STRICT_SHELL[1..].to_vec();
            args.push("-c");
            json!({ "command": STRICT_SHELL[0], "arguments": args })
        }

        fn runner_no_just() -> FakeRunner {
            let mut r = FakeRunner::default();
            r.push_output(Ok(CommandOutput {
                success: false,
                stdout: String::new(),
                stderr: String::new(),
            }));
            r
        }

        fn runner_with_just_json(doc: &serde_json::Value) -> FakeRunner {
            let mut r = FakeRunner::default();
            r.push_output(Ok(CommandOutput {
                success: true,
                stdout: "just 1.40.0\n".to_owned(),
                stderr: String::new(),
            }));
            r.push_output(Ok(CommandOutput {
                success: true,
                stdout: doc.to_string(),
                stderr: String::new(),
            }));
            r
        }

        #[test]
        fn env_split() {
            use proptest::test_runner::{Config, TestRunner};
            let mut runner = TestRunner::new(Config {
                cases: 32,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            });
            runner
                .run(
                    &(proptest::sample::select(vec![
                        "bash", "sh", "dash", "ash", "zsh", "mksh", "ksh",
                    ])),
                    |value| {
                        crate::shell_lint::check_env_split(value);
                        Ok(())
                    },
                )
                .unwrap();
        }

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 6,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn enforces_strict_shell_across_thin_json_scripts_and_workflows(
                interp in any::<ShellInterpreter>(),
                rec_name in proptest::string::string_regex("[a-z][a-z0-9_-]{1,10}")
                    .expect("valid pattern"),
                step_cmd in proptest::string::string_regex("[a-z0-9]{1,12}")
                    .expect("valid pattern"),
            ) {
                let shebang = strict_shebang_literal();
                let wf_shell = strict_workflow_shell_literal();
                let interp = interp.as_str();

                // Clean repo in both thin & JSON modes.
                let ok_repo = create_valid_fixture_repo("verin_slp_ok");
                write_file(ok_repo.path(), "scripts/ok.sh", &format!("{shebang}\necho {step_cmd}\n"));
                write_file(ok_repo.path(), "scripts/rs.rs", "#!/usr/bin/env rust-script\nfn main(){}\n");
                write_file(ok_repo.path(), "scripts/empty.txt", "");
                write_file(ok_repo.path(), ".github/workflows/README.md", "ignored\n");
                fs::create_dir_all(ok_repo.path().join(".github/workflows/subdir.yml")).unwrap();
                write_file(ok_repo.path(), ".github/actions/README.md", "ignored\n");
                write_file(
                    ok_repo.path(),
                    ".github/actions/ok/action.yml",
                    &format!(
                        "name: Ok\nruns:\n  using: composite\n  steps:\n    - name: S\n      shell: {wf_shell}\n      run: echo {step_cmd}\n    - name: U\n      uses: actions/cache@v6.1.0\n",
                    ),
                );
                write_file(
                    ok_repo.path(),
                    ".github/actions/node/action.yaml",
                    "name: Node\nruns:\n  using: node20\n  main: index.js\n",
                );
                write_file(ok_repo.path(), ".github/actions/noruns/action.yml", "name: NoRuns\n");
                write_file(
                    ok_repo.path(),
                    "justfile",
                    &crate::valid_justfile_text().replacen(
                        "check:\n",
                        "[doc(\"a, script \"), doc(x, script, y), doc(\")\", y, script, z)]\ncheck:\n",
                        1,
                    ),
                );
                write_file(
                    ok_repo.path(),
                    ".github/workflows/ci.yml",
                    &format!(
                        "name: Valid\ndefaults:\n  run:\n    shell: {wf_shell}\njobs:\n  build:\n    defaults:\n      run:\n        shell: {wf_shell}\n    steps:\n      - name: S1\n        shell: {wf_shell}\n        run: |+\n          echo {step_cmd}\n      - name: Act\n        uses: example/action@v1\n      - run: echo unnamed\n  reusable:\n    uses: org/repo/.github/workflows/r.yml@main\n",
                    ),
                );
                let mut thin_r = runner_no_just();
                prop_assert!(run(ok_repo.path(), &mut thin_r).is_ok());
                prop_assert!(thin_r.stdin_calls.iter().any(|c| c.args.contains(&"justfile::check".to_owned())));
                prop_assert!(thin_r.stdin_calls.iter().any(|c| c.stdin_data.starts_with(&shebang)));
                let expected_echo = format!("echo {step_cmd}\n");
                prop_assert!(thin_r.stdin_calls.iter().any(|c| c.stdin_data.ends_with(&expected_echo)));

                let ok_doc = json!({
                    "settings": {
                        "shell": strict_shell_json(),
                        "script_interpreter": { "command": STRICT_SHELL[0], "arguments": &STRICT_SHELL[1..] }
                    },
                    "recipes": {
                        format!("rec_{rec_name}"): { "body": [["@echo a"], ["-echo b"]], "shebang": false, "attributes": ["private", { "doc": "hi" }] },
                        "no-attrs": { "body": [["echo na"]], "shebang": false },
                        "sb": { "body": [[&shebang], ["echo sb"]], "shebang": true, "attributes": [] },
                        "sd": { "body": [["echo sd"]], "shebang": true, "attributes": [{ "script": null }] },
                        "se": {
                            "body": [["echo se"]],
                            "shebang": false,
                            "attributes": [{ "script": { "command": STRICT_SHELL[0], "arguments": &STRICT_SHELL[1..] } }]
                        },
                        "empty": { "body": [], "shebang": false, "attributes": [] },
                        "nobody": { "shebang": false, "attributes": [] }
                    },
                    "modules": {
                        "empty_mod": { "settings": { "shell": strict_shell_json() } },
                        "sub": {
                            "settings": { "shell": strict_shell_json() },
                            "recipes": { "r": { "body": [["echo sub"]], "shebang": false, "attributes": [] } },
                            "modules": {
                                "deep": {
                                    "settings": { "shell": strict_shell_json() },
                                    "recipes": { "leaf": { "body": [["echo deep"]], "shebang": false, "attributes": [] } },
                                    "modules": {}
                                }
                            }
                        }
                    }
                });
                let mut json_r = runner_with_just_json(&ok_doc);
                prop_assert!(run(ok_repo.path(), &mut json_r).is_ok());
                prop_assert!(json_r.stdin_calls.iter().any(|c| c.args.contains(&"justfile::sub::deep::leaf".to_owned())));
                prop_assert!(json_r.stdin_calls.iter().any(|c| c.stdin_data.contains("echo a\necho b\n")));

                // JSON mode failures (`just --dump` spawn/exit/parse + bad set shell + bad recipes).
                let mut sp_err = FakeRunner::default();
                sp_err.push_output(Ok(CommandOutput { success: true, stdout: "j".to_owned(), stderr: String::new() }));
                sp_err.push_output(Err("e".to_owned()));
                prop_assert!(run(ok_repo.path(), &mut sp_err).unwrap_err().contains("failed to run"));

                let mut ex_err = FakeRunner::default();
                ex_err.push_output(Ok(CommandOutput { success: true, stdout: "j".to_owned(), stderr: String::new() }));
                ex_err.push_output(Ok(CommandOutput { success: false, stdout: String::new(), stderr: "bad".to_owned() }));
                prop_assert!(run(ok_repo.path(), &mut ex_err).unwrap_err().contains("`just --dump` failed"));

                let mut pj_err = FakeRunner::default();
                pj_err.push_output(Ok(CommandOutput { success: true, stdout: "j".to_owned(), stderr: String::new() }));
                pj_err.push_output(Ok(CommandOutput { success: true, stdout: "{".to_owned(), stderr: String::new() }));
                prop_assert!(run(ok_repo.path(), &mut pj_err).unwrap_err().contains("failed to parse"));

                for (doc, needle) in [
                    (json!({ "settings": {} }), "missing `set shell"),
                    (json!({ "settings": { "shell": { "arguments": ["-c"] } } }), "missing command"),
                    (json!({ "settings": { "shell": { "command": "bash" } } }), "missing arguments"),
                    (json!({ "settings": { "shell": { "command": "bash", "arguments": [1, "-c"] } } }), "non-string"),
                    (json!({ "settings": { "shell": { "command": "bash", "arguments": ["-e"] } } }), "end with"),
                    (json!({ "settings": { "shell": { "command": "sh", "arguments": ["-c"] } } }), "canonical strict shell"),
                ] {
                    let mut r = runner_with_just_json(&doc);
                    prop_assert!(run(ok_repo.path(), &mut r).unwrap_err().contains(needle));
                }

                let bad_doc = json!({
                    "settings": { "shell": strict_shell_json() },
                    "recipes": {
                        "w1": { "body": [["echo 1"]], "shebang": false, "attributes": [{ "script": { "command": "sh", "arguments": [] } }] },
                        "w2": { "body": [["echo 2"]], "shebang": false, "attributes": [{ "script": { "command": "sh", "arguments": [1] } }] },
                        "w3": { "body": [["echo 3"]], "shebang": false, "attributes": [{ "script": { "command": "sh" } }] },
                        "w4": { "body": [["echo 5"]], "shebang": false, "attributes": [{ "script": 42 }] },
                        "w5": { "body": [["echo 6"]], "shebang": false, "attributes": [{ "script": {} }] },
                        "w6": { "body": [["echo 7"]], "shebang": false, "attributes": [{ "script": { "command": 42 } }] },
                        "si": { "body": [["#!/bin/sh"], ["echo ", ["a"]], 1], "shebang": true, "attributes": [] },
                        "bad!": { "body": [["echo 4"]], "shebang": false, "attributes": [] },
                        "big": { "body": [["a".repeat(262_200)]], "shebang": false, "attributes": [] }
                    },
                    "modules": {
                        "wm": {
                            "settings": { "shell": null },
                            "recipes": { "r": { "body": [["echo w"]], "shebang": false, "attributes": [] } },
                            "modules": {}
                        }
                    }
                });
                let mut br = runner_with_just_json(&bad_doc);
                let berr = run(ok_repo.path(), &mut br).unwrap_err();
                prop_assert!(berr.contains("[script-attr]") && berr.contains("[template]") && berr.contains("[shebang]") && berr.contains("invalid recipe name") && berr.contains("out of bounds") && berr.contains("[set-shell]"));

                // Thin mode + scripts + workflows + tool errors + vacuous check.
                let bad_repo = create_valid_fixture_repo("verin_slp_bad");
                let bad_thin = format!(
                    "    orphan\n{set_shell}\n{set_shell}\n# c\nset x\nimport \"a\"\nmod m\nalias a := b\nv := \"1\"\nc \\\n[open\n[p, doc(\"(\"), script(\"sh\")]\n[script:foo]\n[script foo]\n[p, doc(\"ok\")]\nemp:\nrec_{rec_name}:\n    #!/bin/sh\n\techo {{{{a}}}}\n    @echo 1\n    -echo 2\nbig:\n    {}\nbad!:\nunrec\n",
                    "a".repeat(262_200),
                    set_shell = expected_set_shell_line(),
                );
                write_file(bad_repo.path(), "justfile", &bad_thin);
                write_file(bad_repo.path(), "scripts/i1.sh", &format!("#!/bin/{interp}\necho 1\n"));
                write_file(bad_repo.path(), "scripts/i2.sh", &format!("#!{interp}\necho 2\n"));
                write_file(bad_repo.path(), "scripts/i3.sh", &format!("#!/usr/bin/env -S K=1 /bin/{interp}\necho 3\n"));
                write_file(bad_repo.path(), "scripts/i4.sh", &format!("#!/usr/bin/env {interp}\necho 4\n"));
                write_file(bad_repo.path(), "scripts/i5.sh", "#!\necho 5\n");
                write_file(bad_repo.path(), "scripts/i6.sh", "#!/usr/bin/env -S\necho 6\n");
                write_file(bad_repo.path(), "scripts/big.sh", &format!("{shebang}\n{}\n", "a".repeat(262_200)));
                let long_sc = format!("scripts/{}/{}/{}.sh", "a".repeat(200), "b".repeat(200), "c".repeat(120));
                write_file(bad_repo.path(), &long_sc, "#!/bin/sh\n");
                let unr_sc = bad_repo.path().join("scripts/unr.sh");
                fs::write(&unr_sc, "#!/bin/sh\n").unwrap();
                fs::set_permissions(&unr_sc, fs::Permissions::from_mode(0o000)).unwrap();
                let lock_sc = bad_repo.path().join("scripts/lock");
                fs::create_dir_all(&lock_sc).unwrap();
                fs::set_permissions(&lock_sc, fs::Permissions::from_mode(0o000)).unwrap();

                write_file(bad_repo.path(), ".github/workflows/01.yml", ":\n  - [");
                write_file(bad_repo.path(), ".github/workflows/02.yml", "");
                write_file(bad_repo.path(), ".github/workflows/03.yml", "---\na: 1\n---\nb: 2\n");
                write_file(bad_repo.path(), ".github/workflows/04.yml", "- a\n");
                write_file(bad_repo.path(), ".github/workflows/05.yml", "defaults:\n  run:\n    shell: sh\n");
                write_file(bad_repo.path(), ".github/workflows/06.yml", "defaults: 42\n99: x\njobs: 1\n");
                write_file(
                    bad_repo.path(),
                    ".github/workflows/07.yaml",
                    &format!(
                        "defaults:\n  run:\n    shell: {wf_shell}\njobs:\n  1:\n    steps: 1\n  j1:\n    defaults:\n      run:\n        shell: sh\n        Shell: sh\n    steps:\n      - 1\n  j2:\n    defaults:\n      run:\n        shell: 1\n    steps:\n      - name: A\n        shell: sh\n        run: echo 1\n      - name: B\n        shell: 1\n        run: \"  \"\n      - name: C\n        run: 1\n      - name: \"a\\nb\"\n        run: echo 2\n      - name: D\n        run: {}\n",
                        "x".repeat(262_200),
                    ),
                );
                let unr_wf = bad_repo.path().join(".github/workflows/08.yml");
                fs::write(&unr_wf, "a: 1\n").unwrap();
                fs::set_permissions(&unr_wf, fs::Permissions::from_mode(0o000)).unwrap();
                write_file(bad_repo.path(), ".github/actions/bad/action.yml", ":\n  - [");
                write_file(
                    bad_repo.path(),
                    ".github/actions/noshell/action.yaml",
                    "name: Missing\nruns:\n  using: composite\n  steps:\n    - name: M\n      run: echo bad\n",
                );
                let unr_act = bad_repo.path().join(".github/actions/unr/action.yml");
                fs::create_dir_all(unr_act.parent().unwrap()).unwrap();
                fs::write(&unr_act, "name: Unr\n").unwrap();
                fs::set_permissions(&unr_act, fs::Permissions::from_mode(0o000)).unwrap();

                let mut rb = runner_no_just();
                rb.push_stdin(Err("sc".to_owned()));
                rb.push_stdin(Err("fmt".to_owned()));
                let eb = run(bad_repo.path(), &mut rb).unwrap_err();
                fs::set_permissions(&unr_sc, fs::Permissions::from_mode(0o644)).unwrap();
                fs::set_permissions(&lock_sc, fs::Permissions::from_mode(0o755)).unwrap();
                fs::set_permissions(&unr_wf, fs::Permissions::from_mode(0o644)).unwrap();
                fs::set_permissions(&unr_act, fs::Permissions::from_mode(0o644)).unwrap();
                prop_assert!(eb.contains("missing step `shell:"));

                for needle in [
                    "line 1: unexpected indented line",
                    "line 3: duplicate `set shell`",
                    "unsupported directive `set x`",
                    "unsupported directive `import",
                    "unsupported directive `mod m`",
                    "unsupported directive `alias",
                    "unsupported directive `v := \"1\"`",
                    "line continuation",
                    "unclosed or multi-line attribute",
                    "line 12: `[script]`",
                    "line 13: `[script]`",
                    "line 14: `[script]`",
                    "[shebang] scripts/i1.sh",
                    "[shebang] scripts/i2.sh",
                    "[shebang] scripts/i3.sh",
                    "[shebang] scripts/i4.sh",
                    "shell script out of bounds",
                    "invalid repository-relative path",
                    "failed to read file",
                    "failed walking scripts/",
                    "[shellcheck]",
                    "[shfmt]",
                    "failed to parse YAML",
                    "empty YAML document",
                    "single top-level YAML mapping",
                    "top-level `defaults.run.shell` is `sh`",
                    "missing top-level `defaults.run.shell",
                    "`jobs` must be a YAML mapping",
                    "`steps` must be a YAML sequence",
                    "duplicate case-colliding YAML key",
                    "forbidden job shell override",
                    "non-string job `defaults.run.shell`",
                    "must be a YAML mapping",
                    "forbidden step shell override",
                    "non-string step `shell`",
                    "empty `run:` command",
                    "non-string `run:` value",
                    "invalid step label",
                    "shell block out of bounds",
                    "failed to read file",
                    "invalid recipe header",
                    "unrecognized top-level justfile line",
                ] {
                    prop_assert!(eb.contains(needle), "missing `{needle}` in:\n{eb}");
                }
                prop_assert!(!eb.contains("scripts/i5.sh") && !eb.contains("scripts/i6.sh"));

                // Missing set shell, vacuous 0 blocks, unreadable justfile.
                let emp = create_valid_fixture_repo("verin_slp_emp");
                write_file(emp.path(), "justfile", "ok:\n    echo ok\n");
                let mut rn = runner_no_just();
                prop_assert!(run(emp.path(), &mut rn).unwrap_err().contains("missing exact"));

                fs::remove_file(emp.path().join("justfile")).unwrap();
                fs::remove_dir_all(emp.path().join(".github/workflows")).unwrap();
                let mut rv = runner_no_just();
                let ev = run(emp.path(), &mut rv).unwrap_err();
                prop_assert!(ev.contains("failed to read .github/workflows"));
                prop_assert!(ev.contains("vacuous or excessive shell-lint run (0 blocks)"));

                fs::create_dir_all(emp.path().join("justfile")).unwrap();
                let mut rj = runner_no_just();
                prop_assert!(run(emp.path(), &mut rj).unwrap_err().contains("failed to read justfile"));
            }
        }
    }
}
