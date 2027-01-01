//! Subprocess execution, Verus toolchain discovery, bounded CLI/path domain
//! types, and RAII temp cleanup helpers.

use std::env;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Repo-relative normalized path (`1..=256` bytes, no leading `/` or drive
/// prefix, no empty, `.`, or `..` segments, no `\` or ASCII control bytes).
///
/// Only a single leading ASCII letter followed by `:` is rejected as a drive
/// prefix; other colons (such as `dir/a:b` or `1:file`) are accepted.
#[verin::domain(normal_relative_path, bytes(1..=256))]
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct RepoRelPath(String);

/// Single-segment temporary file or directory entry name (`1..=128` bytes,
/// no `/` separator or `.`/`..` path segments).
#[verin::domain(
    normal_relative_path,
    bytes(1..=128),
    each_char(ascii_alphanumeric | '-' | '_' | '.')
)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TempEntryName(String);

/// Bounded Rustup toolchain channel name (e.g. `1.100.1`, `nightly-2026-12-09`).
#[verin::domain(bytes(1..=128), each_char(ascii_alphanumeric | '-' | '_' | '.'))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolchainName(String);

/// Bounded single CLI pass-through argument (`1..=4096` bytes).
#[verin::domain(bytes(1..=4096))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliArg(String);

/// Bounded list of pass-through CLI arguments (`0..=128` arguments).
#[verin::domain(len(0..=128))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtraArgs(Vec<CliArg>);

impl ExtraArgs {
    /// Parses a slice of raw CLI strings into bounded pass-through arguments.
    pub fn parse(raw: &[String]) -> Result<Self, String> {
        let mut parsed = Vec::with_capacity(raw.len());
        for arg in raw {
            let valid = CliArg::try_new(arg.clone())
                .map_err(|e| format!("invalid CLI argument `{arg}`: {e}"))?;
            parsed.push(valid);
        }
        Self::try_new(parsed).map_err(|e| format!("too many CLI arguments: {e}"))
    }

    /// Appends each validated argument as an owned `String` onto `out`.
    pub fn extend_strings(&self, out: &mut Vec<String>) {
        out.extend(self.as_inner().iter().map(|a| a.as_inner().clone()));
    }
}

/// Bounded custom executable path or binary name (`1..=4096` bytes).
#[verin::domain(bytes(1..=4096))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecutablePath(String);

/// Bounded non-empty environment variable value (`1..=65_536` bytes).
#[verin::domain(bytes(1..=65_536))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnvValue(String);

/// Closed set of standard tools invoked by `xtask`.
#[verin::closed_set]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    #[verin(wire = "cargo")]
    Cargo,
    #[verin(wire = "cargo-verus")]
    CargoVerus,
    #[verin(wire = "cargo-verus-mutants")]
    CargoVerusMutants,
    #[verin(wire = "dag-chart")]
    DagChart,
    #[verin(wire = "git")]
    Git,
    #[verin(wire = "mado")]
    Mado,
    #[verin(wire = "just")]
    Just,
    #[verin(wire = "rti")]
    Rti,
    #[verin(wire = "shellcheck")]
    Shellcheck,
    #[verin(wire = "shfmt")]
    Shfmt,
}

/// Closed set of compile-time static environment values used by `xtask`.
#[verin::closed_set]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StaticEnvValue {
    #[verin(wire = "--deny warnings")]
    RustdocDenyWarnings,
    #[verin(wire = "1.100.1")]
    MsrvToolchain,
    #[verin(wire = "nightly-2026-12-09")]
    NightlyToolchain,
}

/// Typed environment value passed to [`CommandRunner`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EnvArg {
    Static(StaticEnvValue),
    Owned(EnvValue),
    Toolchain(ToolchainName),
    Dir(PathBuf),
}

impl EnvArg {
    /// Returns the string representation for subprocess environment wiring.
    pub fn as_str(&self) -> std::borrow::Cow<'_, str> {
        match self {
            Self::Static(s) => std::borrow::Cow::Borrowed(s.as_str()),
            Self::Owned(v) => std::borrow::Cow::Borrowed(v.as_inner().as_str()),
            Self::Toolchain(t) => std::borrow::Cow::Borrowed(t.as_inner().as_str()),
            Self::Dir(p) => p.to_string_lossy(),
        }
    }
}

/// Executable target for subprocess helpers (closed standard tool or bounded override).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Program {
    Tool(Tool),
    Custom(ExecutablePath),
}

impl Program {
    /// Returns the program string passed to `Command::new`.
    pub fn as_str(&self) -> &str {
        match self {
            Self::Tool(tool) => tool.as_str(),
            Self::Custom(path) => path.as_inner().as_str(),
        }
    }
}

/// Closed set of environment variables read or set by `xtask`.
#[verin::closed_set]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnvVar {
    #[verin(wire = "PATH")]
    Path,
    #[verin(wire = "VERUS_Z3_PATH")]
    VerusZ3Path,
    #[verin(wire = "RUSTUP_TOOLCHAIN")]
    RustupToolchain,
    #[verin(wire = "RUSTDOCFLAGS")]
    RustdocFlags,
    #[verin(wire = "TMPDIR")]
    TmpDir,
    #[verin(wire = "CARGO_TARGET_DIR")]
    CargoTargetDir,
    #[verin(wire = "VERIN_COVERAGE_TOOLCHAIN")]
    VerinCoverageToolchain,
    #[verin(wire = "VERUS_MUTANTS_BIN")]
    VerusMutantsBin,
    #[verin(wire = "RTI_BIN")]
    RtiBin,
}

/// Standard-input wiring for `run_status`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StdinMode {
    Inherit,
    Null,
}

/// Captured subprocess result with named fields (no positional stdout/stderr swaps).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandOutput {
    pub success: bool,
    pub stdout: String,
    pub stderr: String,
}

#[verin::closed_set]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VerusToolDir {
    #[verin(wire = ".tools/verus-arm64-macos")]
    Arm64Macos,
    #[verin(wire = ".tools/verus-x86-linux")]
    X86Linux,
}

/// Strips `repo_root` from `path` and parses the result as a `RepoRelPath`.
pub fn parse_repo_rel_path(repo_root: &Path, path: &Path) -> Result<RepoRelPath, String> {
    let rel = path.strip_prefix(repo_root).map_err(|_| {
        format!("path `{}` is outside repository root `{}`", path.display(), repo_root.display())
    })?;
    let normalized = rel.to_string_lossy().replace('\\', "/");
    RepoRelPath::try_new(normalized)
        .map_err(|e| format!("invalid repository-relative path `{}`: {e}", rel.display()))
}

/// Parses a raw `std::env::var` outcome into a bounded optional [`EnvValue`].
pub fn parse_env_var_result(
    var: EnvVar,
    raw: Result<String, env::VarError>,
) -> Result<Option<EnvValue>, String> {
    match raw {
        Ok(val) if val.is_empty() => Ok(None),
        Ok(val) => EnvValue::try_new(val)
            .map(Some)
            .map_err(|e| format!("invalid value for `{}`: {e}", var.as_str())),
        Err(env::VarError::NotPresent) => Ok(None),
        Err(env::VarError::NotUnicode(_)) => {
            Err(format!("environment variable `{}` is not valid UTF-8", var.as_str()))
        }
    }
}

/// Subprocess and environment boundary injected into `xtask` commands so
/// every task is deterministically testable and mutation-testable.
pub trait CommandRunner {
    /// Reads a bounded environment override for `var`, returning `None` when unset or empty.
    fn read_env(&self, var: EnvVar) -> Result<Option<EnvValue>, String>;

    /// Runs `program` with configured stdio and returns an error on non-zero exit.
    fn run_status(
        &mut self,
        program: &Program,
        args: &[&str],
        envs: &[(EnvVar, EnvArg)],
        unset_envs: &[EnvVar],
        stdin: StdinMode,
        cwd: Option<&Path>,
    ) -> Result<(), String>;

    /// Runs `program` and captures stdout and stderr into a named [`CommandOutput`].
    fn run_output(
        &mut self,
        program: &Program,
        args: &[&str],
        envs: &[(EnvVar, EnvArg)],
        cwd: Option<&Path>,
    ) -> Result<CommandOutput, String>;

    /// Runs `program` with piped `stdin_data` and returns an error with combined output on failure.
    fn run_stdin_program(
        &mut self,
        program: &Program,
        args: &[&str],
        stdin_data: &str,
    ) -> Result<(), String>;
}

/// Production [`CommandRunner`] backed by `std::env` and `std::process::Command`.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemRunner;

fn format_failed_output(stdout: &str, stderr: &str) -> String {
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
    msg
}

fn spawn_with_stdin(
    name: &str,
    args: &[&str],
    stdin_data: &str,
) -> std::io::Result<std::process::Output> {
    let child = Command::new(name)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    deliver_stdin(child, stdin_data)
}

// A failing tool explains more than a closed pipe; a succeeding tool must have
// been sent all of its stdin payload. A write that succeeds only means the pipe
// accepted the bytes: a tool that never reads its stdin can still exit with 0.
fn deliver_stdin(
    mut child: std::process::Child,
    stdin_data: &str,
) -> std::io::Result<std::process::Output> {
    let delivery = child.stdin.take().map(|mut stdin| stdin.write_all(stdin_data.as_bytes()));
    child.wait_with_output().and_then(|output| {
        if output.status.success() {
            delivery.transpose()?;
        }
        Ok(output)
    })
}

impl CommandRunner for SystemRunner {
    fn read_env(&self, var: EnvVar) -> Result<Option<EnvValue>, String> {
        parse_env_var_result(var, env::var(var.as_str()))
    }

    fn run_status(
        &mut self,
        program: &Program,
        args: &[&str],
        envs: &[(EnvVar, EnvArg)],
        unset_envs: &[EnvVar],
        stdin: StdinMode,
        cwd: Option<&Path>,
    ) -> Result<(), String> {
        let name = program.as_str();
        let mut cmd = Command::new(name);
        cmd.args(args);
        for key in unset_envs {
            cmd.env_remove(key.as_str());
        }
        for (k, v) in envs {
            cmd.env(k.as_str(), v.as_str().as_ref());
        }
        if matches!(stdin, StdinMode::Null) {
            cmd.stdin(Stdio::null());
        }
        if let Some(dir) = cwd {
            cmd.current_dir(dir);
        }
        let status = cmd.status().map_err(|e| format!("failed to spawn `{name}`: {e}"))?;
        if status.success() { Ok(()) } else { Err(format!("`{name}` exited with status {status}")) }
    }

    fn run_output(
        &mut self,
        program: &Program,
        args: &[&str],
        envs: &[(EnvVar, EnvArg)],
        cwd: Option<&Path>,
    ) -> Result<CommandOutput, String> {
        let name = program.as_str();
        let mut cmd = Command::new(name);
        cmd.args(args);
        for (k, v) in envs {
            cmd.env(k.as_str(), v.as_str().as_ref());
        }
        if let Some(dir) = cwd {
            cmd.current_dir(dir);
        }
        let output = cmd.output().map_err(|e| format!("failed to spawn `{name}`: {e}"))?;
        Ok(CommandOutput {
            success: output.status.success(),
            stdout: if matches!(program, Program::Tool(Tool::Git)) {
                String::from_utf8(output.stdout)
                    .map_err(|e| format!("invalid UTF-8 from git: {e}"))?
            } else {
                String::from_utf8_lossy(&output.stdout).into_owned()
            },
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        })
    }

    fn run_stdin_program(
        &mut self,
        program: &Program,
        args: &[&str],
        stdin_data: &str,
    ) -> Result<(), String> {
        let name = program.as_str();
        let output = spawn_with_stdin(name, args, stdin_data)
            .map_err(|e| format!("failed to run `{name}`: {e}"))?;

        if output.status.success() {
            Ok(())
        } else {
            Err(format_failed_output(
                &String::from_utf8_lossy(&output.stdout),
                &String::from_utf8_lossy(&output.stderr),
            ))
        }
    }
}

/// Closed set of safe single-segment temp file prefixes for PID-scoped files.
#[verin::closed_set]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TempFilePrefix {
    #[verin(wire = "verin-llvm-cov")]
    LlvmCov,
}

/// Closed set of safe single-segment temp directory prefixes for PID-scoped dirs.
#[verin::closed_set]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TempDirPrefix {
    #[verin(wire = "mutants-tmp")]
    MutantsTmp,
}

// Only exclusive creation transfers cleanup ownership to the guard. The path is
// absolute UTF-8 text so subprocesses in another working directory open the
// same file.
fn reserve_temp(
    base: &Path,
    stem: &str,
    suffix: &str,
    create: fn(&str) -> std::io::Result<()>,
) -> Result<String, String> {
    let base = std::path::absolute(base)
        .map_err(|e| format!("invalid temp dir {}: {e}", base.display()))?
        .into_os_string()
        .into_string()
        .map_err(|raw| format!("temp dir {} is not valid UTF-8", raw.display()))?;
    let mut path = format!("{base}/{stem}{suffix}");
    loop {
        match create(&path) {
            Ok(()) => return Ok(path),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
                path = format!("{base}/{stem}-{seq}{suffix}");
            }
            Err(e) => return Err(format!("failed to create temp entry {path}: {e}")),
        }
    }
}

/// RAII cleanup guard for a single temporary file inside `std::env::temp_dir()`.
pub struct TempFileGuard {
    path: String,
}

impl TempFileGuard {
    /// Creates a guard for a validated single-segment entry inside `std::env::temp_dir()`.
    #[cfg(test)]
    pub fn in_system_temp(name: &TempEntryName) -> Result<Self, String> {
        Self::create(&env::temp_dir(), name.as_inner(), "")
    }

    /// Reserves a fresh PID-scoped report without adopting a prior run's file.
    pub fn in_system_temp_pid_json(prefix: TempFilePrefix) -> Result<Self, String> {
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let stem = format!("{}-{}-{seq}", prefix.as_str(), std::process::id());
        Self::create(&env::temp_dir(), &stem, ".json")
    }

    /// Reserves a new file under `base`, retrying with a suffix on collision.
    pub fn create(base: &Path, stem: &str, suffix: &str) -> Result<Self, String> {
        reserve_temp(base, stem, suffix, |path| fs::File::create_new(path).map(drop))
            .map(|path| Self { path })
    }

    /// Returns the guarded path as absolute UTF-8 text.
    pub fn as_str(&self) -> &str {
        &self.path
    }

    /// Returns the guarded path.
    pub fn path(&self) -> &Path {
        Path::new(&self.path)
    }
}

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        drop(fs::remove_file(&self.path));
    }
}

/// RAII cleanup guard for a single temporary directory anchored under a parent directory.
pub struct TempDirGuard {
    path: String,
}

impl TempDirGuard {
    /// Creates a fresh child directory, retrying with a suffix on collision.
    #[cfg(test)]
    pub fn create_under(base: &Path, name: &TempEntryName) -> Result<Self, String> {
        Self::create(base, name.as_inner())
    }

    /// Creates a fresh PID-scoped temp directory under the given parent.
    pub fn create_under_pid(base: &Path, prefix: TempDirPrefix) -> Result<Self, String> {
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        Self::create(base, &format!("{}-{}-{seq}", prefix.as_str(), std::process::id()))
    }

    fn create(base: &Path, stem: &str) -> Result<Self, String> {
        fs::create_dir_all(base)
            .map_err(|e| format!("failed to create temp dir parent {}: {e}", base.display()))?;
        reserve_temp(base, stem, "", |path| fs::create_dir(path)).map(|path| Self { path })
    }

    /// Returns the guarded directory path.
    pub fn path(&self) -> &Path {
        Path::new(&self.path)
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.path));
    }
}

/// Returns environment overrides prepending a local `.tools/verus-*` directory
/// (if present) and setting `VERUS_Z3_PATH`.
pub fn verus_env(
    repo_root: &Path,
    runner: &impl CommandRunner,
) -> Result<Vec<(EnvVar, EnvArg)>, String> {
    let Some(dir) =
        VerusToolDir::members().iter().map(|d| repo_root.join(d.as_str())).find(|p| p.is_dir())
    else {
        return Ok(Vec::new());
    };

    let new_path = match runner.read_env(EnvVar::Path)? {
        Some(existing) => format!("{}:{}", dir.display(), existing.as_inner()),
        None => dir.display().to_string(),
    };
    let z3_res = match runner.read_env(EnvVar::VerusZ3Path)? {
        Some(existing) => Ok(existing),
        None => EnvValue::try_new(dir.join("z3").display().to_string()),
    };
    EnvValue::try_new(new_path)
        .and_then(|path_val| {
            z3_res.map(|z3_val| {
                vec![
                    (EnvVar::Path, EnvArg::Owned(path_val)),
                    (EnvVar::VerusZ3Path, EnvArg::Owned(z3_val)),
                ]
            })
        })
        .map_err(|err| format!("invalid environment override: {err}"))
}

#[cfg(test)]
#[allow(dead_code)]
pub(crate) mod test_support {
    use std::collections::{BTreeMap, VecDeque};
    use std::fmt::Write as _;
    use std::fs;
    use std::path::{Path, PathBuf};

    use super::{
        CommandOutput, CommandRunner, EnvArg, EnvValue, EnvVar, Program, StdinMode, TEMP_SEQ,
        TempDirGuard, TempEntryName,
    };

    pub(crate) fn write_file(root: &Path, rel: &str, content: &str) {
        let path = root.join(rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, content).unwrap();
    }

    pub(crate) fn verus_directives(body: usize, trait_spec: usize, type_spec: usize) -> String {
        let mut out = String::from("verus! {\n");
        for i in 0..body {
            let _ = writeln!(out, "#[verifier::external_body] fn b{i}() {{}}");
        }
        for i in 0..trait_spec {
            let _ = writeln!(out, "#[verifier::external_trait_specification] trait Tr{i} {{}}");
        }
        for i in 0..type_spec {
            let _ = writeln!(out, "#[verifier::external_type_specification] struct Ty{i};");
        }
        out.push_str("}\n");
        out
    }

    /// Creates a self-contained minimal repository passing `verify`, `shell_lint`,
    /// `llms_full --check`, `examples`, and `verify_justfile_parity`.
    pub(crate) fn create_valid_fixture_repo(prefix: &str) -> TempDirGuard {
        let seq = TEMP_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let name =
            TempEntryName::try_new(format!("{prefix}_{}_{seq}", std::process::id())).unwrap();
        let dir = TempDirGuard::create_under(&std::env::temp_dir(), &name).unwrap();
        let r = dir.path();

        write_file(r, "Cargo.toml", "[[example]]\nname = \"demo\"\n");
        write_file(r, "README.md", "# verin\n");
        write_file(r, "skills/verin/SKILL.md", "# skill\n");
        write_file(r, "examples/demo.rs", "fn main() {}\n");

        write_file(r, "src/lib.rs", "pub fn ok() {}\n");
        write_file(r, "crates/verin-core/src/kernel/carrier.rs", &verus_directives(3, 0, 0));
        write_file(r, "crates/verin-core/src/kernel/traits.rs", &verus_directives(1, 0, 0));
        write_file(r, "crates/verin-core/src/verus_proofs.rs", &verus_directives(7, 6, 47));
        write_file(r, "crates/verin-macros-impl/src/verus_emit.rs", &verus_directives(1, 0, 2));
        write_file(r, "tests/verus_consumer/src/lib.rs", "pub fn ok() {}\n");
        write_file(r, "tests/plain_consumer/src/lib.rs", "pub fn ok() {}\n");
        write_file(r, "tests/no_std_consumer/src/lib.rs", "pub fn ok() {}\n");
        write_file(r, "tests/feature_matrix/src/bin/sample.rs", "pub fn ok() {}\n");
        write_file(r, "xtask/src/lib.rs", "pub fn ok() {}\n");

        write_file(
            r,
            "docs/verification.md",
            concat!(
                "# TCB\n\n",
                "| File | Directive | Count | Purpose |\n",
                "| --- | --- | --- | --- |\n",
                "| `crates/verin-core/src/kernel/carrier.rs` | `verifier::external_body` (`A`) | 3 | a |\n",
                "| `crates/verin-core/src/kernel/traits.rs` | `verifier::external_body` (`A`) | 1 | a |\n",
                "| `crates/verin-core/src/verus_proofs.rs` | `verifier::external_body` (`A`) | 7 | a |\n",
                "| `crates/verin-core/src/verus_proofs.rs` | `verifier::external_trait_specification` (`A`) | 6 | a |\n",
                "| `crates/verin-core/src/verus_proofs.rs` | `verifier::external_type_specification` (`A`) | 47 | a |\n",
                "| `crates/verin-macros-impl/src/verus_emit.rs` | `verifier::external_body` (`A`) | 1 | a |\n",
                "| `crates/verin-macros-impl/src/verus_emit.rs` | `verifier::external_type_specification` (`A`) | 2 | a |\n",
                "\nEnd.\n",
            ),
        );

        write_file(r, "justfile", &crate::valid_justfile_text());
        write_file(
            r,
            "plan.yaml",
            concat!(
                "tasks:\n",
                "- id: T-1\n",
                "  title: Fixture task\n",
                "  status: completed\n",
                "  evidence: Verified in fixture\n",
            ),
        );
        write_file(
            r,
            "tests/feature_matrix/Cargo.toml",
            concat!(
                "[package]\n",
                "name = \"feature_matrix\"\n",
                "version = \"0.0.0\"\n",
                "[[bin]]\n",
                "name = \"sample\"\n",
                "path = \"src/bin/sample.rs\"\n",
            ),
        );
        write_file(
            r,
            "tests/feature_matrix/inventory.toml",
            concat!(
                "transitions = []\n",
                "[[bins]]\n",
                "bin = \"sample\"\n",
                "role = \"declaration\"\n",
                "[[cells]]\n",
                "bin = \"sample\"\n",
                "features = []\n",
                "expect = \"ok\"\n",
            ),
        );
        write_file(
            r,
            ".github/workflows/ci.yml",
            concat!(
                "name: CI\n",
                "defaults:\n",
                "  run:\n",
                "    shell: bash --noprofile --norc -o errexit -o errtrace -o nounset -o pipefail {0}\n",
                "jobs:\n",
                "  check:\n",
                "    steps:\n",
                "      - name: Check\n",
                "        run: echo ok\n",
            ),
        );
        crate::llms_full::run(r, crate::llms_full::LlmsFullMode::Write).unwrap();
        dir
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub(crate) struct RecordedStatus {
        pub(crate) program: String,
        pub(crate) args: Vec<String>,
        pub(crate) envs: Vec<(EnvVar, String)>,
        pub(crate) unset_envs: Vec<EnvVar>,
        pub(crate) stdin: StdinMode,
        pub(crate) cwd: Option<PathBuf>,
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub(crate) struct RecordedOutput {
        pub(crate) program: String,
        pub(crate) args: Vec<String>,
        pub(crate) envs: Vec<(EnvVar, String)>,
        pub(crate) cwd: Option<PathBuf>,
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub(crate) struct RecordedStdin {
        pub(crate) program: String,
        pub(crate) args: Vec<String>,
        pub(crate) stdin_data: String,
    }

    #[derive(Default)]
    pub(crate) struct FakeRunner {
        pub(crate) envs: BTreeMap<String, Result<Option<EnvValue>, String>>,
        pub(crate) status_results: VecDeque<Result<(), String>>,
        pub(crate) output_results: VecDeque<Result<CommandOutput, String>>,
        pub(crate) stdin_results: VecDeque<Result<(), String>>,
        pub(crate) write_output_path: Option<String>,
        pub(crate) status_calls: Vec<RecordedStatus>,
        pub(crate) output_calls: Vec<RecordedOutput>,
        pub(crate) stdin_calls: Vec<RecordedStdin>,
    }

    impl FakeRunner {
        pub(crate) fn set_env(&mut self, var: EnvVar, value: &str) {
            self.envs.insert(
                var.as_str().to_owned(),
                Ok(Some(EnvValue::try_new(value.to_owned()).unwrap())),
            );
        }

        pub(crate) fn set_env_err(&mut self, var: EnvVar, err: &str) {
            self.envs.insert(var.as_str().to_owned(), Err(err.to_owned()));
        }

        pub(crate) fn push_status(&mut self, res: Result<(), String>) {
            self.status_results.push_back(res);
        }

        pub(crate) fn push_output(&mut self, res: Result<CommandOutput, String>) {
            self.output_results.push_back(res);
        }

        pub(crate) fn push_stdin(&mut self, res: Result<(), String>) {
            self.stdin_results.push_back(res);
        }
    }

    impl CommandRunner for FakeRunner {
        fn read_env(&self, var: EnvVar) -> Result<Option<EnvValue>, String> {
            self.envs.get(var.as_str()).cloned().unwrap_or(Ok(None))
        }

        fn run_status(
            &mut self,
            program: &Program,
            args: &[&str],
            envs: &[(EnvVar, EnvArg)],
            unset_envs: &[EnvVar],
            stdin: StdinMode,
            cwd: Option<&Path>,
        ) -> Result<(), String> {
            if let Some(payload) = &self.write_output_path {
                for pair in args.windows(2) {
                    if pair[0] == "--output-path" {
                        fs::write(pair[1], payload)
                            .map_err(|e| {
                                format!("failed to write FakeRunner fixture {}: {e}", pair[1])
                            })
                            .unwrap();
                    }
                }
            }
            self.status_calls.push(RecordedStatus {
                program: program.as_str().to_owned(),
                args: args.iter().map(|s| (*s).to_owned()).collect(),
                envs: envs.iter().map(|(k, v)| (*k, v.as_str().into_owned())).collect(),
                unset_envs: unset_envs.to_vec(),
                stdin,
                cwd: cwd.map(Path::to_path_buf),
            });
            self.status_results.pop_front().unwrap_or(Ok(()))
        }

        fn run_output(
            &mut self,
            program: &Program,
            args: &[&str],
            envs: &[(EnvVar, EnvArg)],
            cwd: Option<&Path>,
        ) -> Result<CommandOutput, String> {
            self.output_calls.push(RecordedOutput {
                program: program.as_str().to_owned(),
                args: args.iter().map(|s| (*s).to_owned()).collect(),
                envs: envs.iter().map(|(k, v)| (*k, v.as_str().into_owned())).collect(),
                cwd: cwd.map(Path::to_path_buf),
            });
            self.output_results.pop_front().unwrap_or_else(|| {
                Ok(CommandOutput { success: true, stdout: String::new(), stderr: String::new() })
            })
        }

        fn run_stdin_program(
            &mut self,
            program: &Program,
            args: &[&str],
            stdin_data: &str,
        ) -> Result<(), String> {
            self.stdin_calls.push(RecordedStdin {
                program: program.as_str().to_owned(),
                args: args.iter().map(|s| (*s).to_owned()).collect(),
                stdin_data: stdin_data.to_owned(),
            });
            self.stdin_results.pop_front().unwrap_or(Ok(()))
        }
    }
}

#[cfg(test)]
fn check_failed_write(value: &str) {
    let dir = crate::cmd::test_support::create_valid_fixture_repo("pipe");
    let file = dir.path().join("received");
    let sh = Program::Custom(ExecutablePath::try_new("/bin/sh".to_owned()).unwrap());
    let send = |script| {
        let args = ["-c", script, "test", file.to_str().unwrap()];
        SystemRunner.run_stdin_program(&sh, &args, value)
    };
    send(r#"cat > "$1""#).unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), value);
    assert_eq!(send("cat >/dev/null; echo rejected >&2; exit 1").unwrap_err(), "rejected");

    // A shut-down UnixStream fails every write regardless of buffer size or timing.
    let deliver = |script| {
        let (stdin, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
        stdin.shutdown(std::net::Shutdown::Write).unwrap();
        let mut child = Command::new("/bin/sh")
            .args(["-c", script])
            .stdin(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin = Some(std::os::fd::OwnedFd::from(stdin).into());
        deliver_stdin(child, value)
    };
    assert_eq!(deliver("exit 0").unwrap_err().kind(), std::io::ErrorKind::BrokenPipe);
    assert_eq!(deliver("echo rejected >&2; exit 1").unwrap().stderr, b"rejected\n");
}

#[cfg(test)]
mod tests {
    mod extra_args {
        mod parse {
            use super::super::super::ExtraArgs;

            #[test]
            fn accepts_valid_args_and_rejects_empty_or_oversized_slices() {
                let parsed =
                    ExtraArgs::parse(&["--coverage".to_owned(), "--all".to_owned()]).unwrap();
                let mut out = Vec::new();
                parsed.extend_strings(&mut out);
                assert_eq!(out, vec!["--coverage".to_owned(), "--all".to_owned()]);
                assert!(ExtraArgs::parse(&[]).is_ok());
                assert!(ExtraArgs::parse(&[String::new()]).is_err());
                assert!(ExtraArgs::parse(&vec!["x".to_owned(); 129]).is_err());
            }
        }

        mod extend_strings {
            use super::super::super::ExtraArgs;

            #[test]
            fn appends_parsed_arguments_in_order() {
                let parsed = ExtraArgs::parse(&["--jobs".to_owned(), "4".to_owned()]).unwrap();
                let mut out = vec!["--coverage".to_owned()];
                parsed.extend_strings(&mut out);
                assert_eq!(out, vec!["--coverage".to_owned(), "--jobs".to_owned(), "4".to_owned()]);
            }
        }
    }

    mod env_arg {
        mod as_str {
            use std::path::PathBuf;

            use super::super::super::{EnvArg, EnvValue, StaticEnvValue, ToolchainName};

            #[test]
            fn formats_static_owned_and_dir_variants() {
                for &member in StaticEnvValue::members() {
                    assert_eq!(EnvArg::Static(member).as_str().as_ref(), member.as_str());
                }
                let owned = EnvValue::try_new("custom".to_owned()).unwrap();
                assert_eq!(EnvArg::Owned(owned).as_str().as_ref(), "custom");
                let tc = ToolchainName::try_new("nightly-2026-12-09".to_owned()).unwrap();
                assert_eq!(EnvArg::Toolchain(tc).as_str().as_ref(), "nightly-2026-12-09");
                assert_eq!(EnvArg::Dir(PathBuf::from("/tmp/x")).as_str().as_ref(), "/tmp/x");
            }
        }
    }

    mod program {
        mod as_str {
            use super::super::super::{ExecutablePath, Program, Tool};

            #[test]
            fn returns_tool_name_or_custom_executable_path() {
                assert_eq!(Program::Tool(Tool::Cargo).as_str(), "cargo");
                let custom = ExecutablePath::try_new("/usr/local/bin/rti".to_owned()).unwrap();
                assert_eq!(Program::Custom(custom).as_str(), "/usr/local/bin/rti");
            }
        }
    }

    mod parse_repo_rel_path {
        use std::path::Path;

        use super::super::{RepoRelPath, parse_repo_rel_path};

        #[test]
        fn accepts_descendant_paths_and_rejects_outside_or_empty_paths() {
            let root = Path::new("/repo");
            assert_eq!(
                parse_repo_rel_path(root, Path::new("/repo/src/lib.rs")).unwrap(),
                RepoRelPath::try_new("src/lib.rs".to_owned()).unwrap()
            );
            let outside = parse_repo_rel_path(root, Path::new("/other/src/lib.rs")).unwrap_err();
            assert!(outside.contains("outside repository root"));
            let invalid = parse_repo_rel_path(root, root).unwrap_err();
            assert!(invalid.contains("invalid repository-relative path"));
        }

        #[test]
        fn rejects_colon_only_after_single_leading_ascii_letter() {
            for valid in ["1:file", "ab:c", "dir/a:b", "é:c"] {
                assert!(RepoRelPath::try_new(valid.to_owned()).is_ok(), "{valid}");
            }
            for invalid in ["C:foo", "a:b", "z:/dir"] {
                assert!(RepoRelPath::try_new(invalid.to_owned()).is_err(), "{invalid}");
            }
        }
    }

    mod parse_env_var_result {
        use std::env::VarError;
        use std::ffi::OsString;
        #[cfg(unix)]
        use std::os::unix::ffi::OsStringExt;

        use super::super::{EnvValue, EnvVar, parse_env_var_result};

        #[test]
        fn handles_present_empty_oversized_absent_and_non_utf8_values() {
            assert_eq!(parse_env_var_result(EnvVar::Path, Ok(String::new())), Ok(None));
            assert_eq!(
                parse_env_var_result(EnvVar::Path, Ok("/usr/bin".to_owned())),
                Ok(Some(EnvValue::try_new("/usr/bin".to_owned()).unwrap()))
            );
            let oversized = "x".repeat(65_537);
            let err = parse_env_var_result(EnvVar::Path, Ok(oversized)).unwrap_err();
            assert!(err.contains("invalid value for `PATH`"));
            assert_eq!(parse_env_var_result(EnvVar::Path, Err(VarError::NotPresent)), Ok(None));
            #[cfg(unix)]
            let non_utf8 = OsString::from_vec(vec![0xff]);
            #[cfg(not(unix))]
            let non_utf8 = OsString::from("bad");
            let utf8_err = parse_env_var_result(EnvVar::Path, Err(VarError::NotUnicode(non_utf8)))
                .unwrap_err();
            assert!(utf8_err.contains("not valid UTF-8"));
        }
    }

    mod system_runner {
        mod command_runner {
            mod read_env {
                use super::super::super::super::{CommandRunner, EnvVar, SystemRunner};

                #[test]
                fn reads_process_environment_without_error() {
                    let runner = SystemRunner;
                    assert!(runner.read_env(EnvVar::Path).unwrap().is_some());
                }
            }

            mod run_status {
                use std::path::Path;

                use super::super::super::super::{
                    CommandRunner, EnvArg, EnvValue, EnvVar, ExecutablePath, Program, StdinMode,
                    SystemRunner,
                };

                #[test]
                fn handles_success_failure_env_stdin_cwd_and_spawn_error() {
                    let mut runner = SystemRunner;
                    let sh =
                        Program::Custom(ExecutablePath::try_new("/bin/sh".to_owned()).unwrap());
                    let val = EnvArg::Owned(EnvValue::try_new("hello".to_owned()).unwrap());
                    runner
                        .run_status(
                            &sh,
                            &[
                                "-c",
                                "test \"$RUSTDOCFLAGS\" = hello && test -z \"${TMPDIR:-}\" && test . -ef /tmp && test /dev/fd/0 -ef /dev/null",
                            ],
                            &[(EnvVar::RustdocFlags, val)],
                            &[EnvVar::TmpDir],
                            StdinMode::Null,
                            Some(Path::new("/tmp")),
                        )
                        .unwrap();
                    runner
                        .run_status(&sh, &["-c", "exit 0"], &[], &[], StdinMode::Inherit, None)
                        .unwrap();

                    let fail = runner
                        .run_status(&sh, &["-c", "exit 1"], &[], &[], StdinMode::Null, None)
                        .unwrap_err();
                    assert!(fail.contains("exited with status"));

                    let missing = Program::Custom(
                        ExecutablePath::try_new("/nonexistent/verin-missing-bin".to_owned())
                            .unwrap(),
                    );
                    let spawn_err = runner
                        .run_status(&missing, &[], &[], &[], StdinMode::Null, None)
                        .unwrap_err();
                    assert!(spawn_err.contains("failed to spawn"));
                }
            }

            mod run_output {
                use std::path::Path;

                use super::super::super::super::{
                    CommandRunner, EnvArg, EnvValue, EnvVar, ExecutablePath, Program, SystemRunner,
                };

                #[test]
                fn captures_stdout_stderr_status_env_cwd_and_spawn_error() {
                    let mut runner = SystemRunner;
                    let sh =
                        Program::Custom(ExecutablePath::try_new("/bin/sh".to_owned()).unwrap());
                    let val = EnvArg::Owned(EnvValue::try_new("verin_out".to_owned()).unwrap());
                    let ok = runner
                        .run_output(
                            &sh,
                            &[
                                "-c",
                                "test . -ef /tmp && printf '%s' \"$RUSTDOCFLAGS\"; printf 'err' >&2",
                            ],
                            &[(EnvVar::RustdocFlags, val)],
                            Some(Path::new("/tmp")),
                        )
                        .unwrap();
                    assert!(ok.success);
                    assert_eq!(ok.stdout, "verin_out");
                    assert_eq!(ok.stderr, "err");

                    let bad = runner.run_output(&sh, &["-c", "exit 1"], &[], None).unwrap();
                    assert!(!bad.success);

                    let missing = Program::Custom(
                        ExecutablePath::try_new("/nonexistent/verin-missing-bin".to_owned())
                            .unwrap(),
                    );
                    let err = runner.run_output(&missing, &[], &[], None).unwrap_err();
                    assert!(err.contains("failed to spawn"));
                }
            }

            mod run_stdin_program {
                use super::super::super::super::{
                    CommandRunner, ExecutablePath, Program, SystemRunner,
                };

                #[test]
                fn failed_write() {
                    crate::cmd::check_failed_write("x");
                }

                #[test]
                fn pipes_stdin_and_formats_all_failure_output_combinations() {
                    let mut runner = SystemRunner;
                    let sh =
                        Program::Custom(ExecutablePath::try_new("/bin/sh".to_owned()).unwrap());
                    runner.run_stdin_program(&sh, &["-c", "test \"$(cat)\" = ok"], "ok").unwrap();

                    let out_only = runner
                        .run_stdin_program(&sh, &["-c", "printf 'out_msg\\n'; exit 1"], "")
                        .unwrap_err();
                    assert_eq!(out_only, "out_msg");

                    let err_only = runner
                        .run_stdin_program(&sh, &["-c", "printf 'err_msg\\n' >&2; exit 1"], "")
                        .unwrap_err();
                    assert_eq!(err_only, "err_msg");

                    let both = runner
                        .run_stdin_program(
                            &sh,
                            &["-c", "printf 'out\\n'; printf 'err\\n' >&2; exit 1"],
                            "",
                        )
                        .unwrap_err();
                    assert_eq!(both, "out\nerr");

                    let empty = runner.run_stdin_program(&sh, &["-c", "exit 1"], "").unwrap_err();
                    assert_eq!(empty, "");

                    let missing = Program::Custom(
                        ExecutablePath::try_new("/nonexistent/verin-missing-bin".to_owned())
                            .unwrap(),
                    );
                    let spawn_err = runner.run_stdin_program(&missing, &[], "").unwrap_err();
                    assert_ne!(spawn_err, "");
                }
            }
        }
    }

    mod fake_runner {
        mod command_runner {
            mod run_status {
                use std::fs;

                use super::super::super::super::test_support::FakeRunner;
                use super::super::super::super::{
                    CommandRunner, Program, StdinMode, TempDirGuard, TempEntryName, Tool,
                };

                fn fixture_dir(label: &str) -> TempDirGuard {
                    let name = TempEntryName::try_new(format!(
                        "verin_fake_runner_{label}_{}",
                        std::process::id()
                    ))
                    .unwrap();
                    TempDirGuard::create_under(&std::env::temp_dir(), &name).unwrap()
                }

                #[test]
                fn writes_payload_to_every_output_path_and_returns_queued_status() {
                    let dir = fixture_dir("writes");
                    let first = dir.path().join("first.json");
                    let second = dir.path().join("second.json");
                    fs::write(&second, "stale").unwrap();
                    let first_arg = first.display().to_string();
                    let second_arg = second.display().to_string();
                    let mut runner = FakeRunner {
                        write_output_path: Some("fresh".to_owned()),
                        ..FakeRunner::default()
                    };
                    runner.push_status(Err("queued".to_owned()));
                    let result = runner.run_status(
                        &Program::Tool(Tool::Cargo),
                        &["--output-path", &first_arg, "--output-path", &second_arg],
                        &[],
                        &[],
                        StdinMode::Inherit,
                        None,
                    );
                    assert_eq!(result, Err("queued".to_owned()));
                    assert_eq!(fs::read_to_string(&first).unwrap(), "fresh");
                    assert_eq!(fs::read_to_string(&second).unwrap(), "fresh");
                }

                #[test]
                #[should_panic(expected = "missing-parent/report.json")]
                fn panics_when_a_fixture_write_fails_under_the_default_ok_status() {
                    let dir = fixture_dir("default_status");
                    let missing = dir.path().join("missing-parent/report.json");
                    let missing_arg = missing.display().to_string();
                    let mut runner = FakeRunner {
                        write_output_path: Some("{}".to_owned()),
                        ..FakeRunner::default()
                    };
                    drop(runner.run_status(
                        &Program::Tool(Tool::Cargo),
                        &["--output-path", &missing_arg],
                        &[],
                        &[],
                        StdinMode::Inherit,
                        None,
                    ));
                }

                #[test]
                #[should_panic(expected = "missing-parent/fixture.json")]
                fn panics_when_any_output_path_fixture_write_fails() {
                    let dir = fixture_dir("missing_parent");
                    let ok = dir.path().join("ok.json").display().to_string();
                    let missing = dir.path().join("missing-parent/fixture.json");
                    let missing_arg = missing.display().to_string();
                    let mut runner = FakeRunner {
                        write_output_path: Some(String::new()),
                        ..FakeRunner::default()
                    };
                    runner.push_status(Err("queued".to_owned()));
                    drop(runner.run_status(
                        &Program::Tool(Tool::Cargo),
                        &["--output-path", &ok, "--output-path", &missing_arg],
                        &[],
                        &[],
                        StdinMode::Inherit,
                        None,
                    ));
                }
            }
        }
    }

    mod verus_env {
        use std::fs;

        use super::super::test_support::FakeRunner;
        use super::super::{EnvVar, TempDirGuard, TempEntryName, verus_env};

        #[test]
        fn discovers_verus_dir_and_merges_path_and_z3_overrides() {
            let name =
                TempEntryName::try_new(format!("verin_verus_env_test_{}", std::process::id()))
                    .unwrap();
            let dir = TempDirGuard::create_under(&std::env::temp_dir(), &name).unwrap();
            let mut runner = FakeRunner::default();
            assert_eq!(verus_env(dir.path(), &runner).unwrap(), Vec::new());

            let verus_dir = dir.path().join(".tools/verus-arm64-macos");
            fs::create_dir_all(&verus_dir).unwrap();

            // Neither PATH nor VERUS_Z3_PATH set.
            let envs_empty = verus_env(dir.path(), &runner).unwrap();
            assert_eq!(envs_empty.len(), 2);
            assert_eq!(envs_empty[0].0, EnvVar::Path);
            assert_eq!(envs_empty[0].1.as_str().as_ref(), verus_dir.display().to_string());
            assert_eq!(envs_empty[1].0, EnvVar::VerusZ3Path);
            assert_eq!(
                envs_empty[1].1.as_str().as_ref(),
                verus_dir.join("z3").display().to_string()
            );

            // Both PATH and VERUS_Z3_PATH set.
            runner.set_env(EnvVar::Path, "/usr/bin");
            runner.set_env(EnvVar::VerusZ3Path, "/custom/z3");
            let envs_set = verus_env(dir.path(), &runner).unwrap();
            assert_eq!(
                envs_set[0].1.as_str().as_ref(),
                format!("{}:/usr/bin", verus_dir.display())
            );
            assert_eq!(envs_set[1].1.as_str().as_ref(), "/custom/z3");

            // Propagates env errors and oversized PATH override.
            runner.set_env(EnvVar::Path, &"a".repeat(65_536));
            assert!(
                verus_env(dir.path(), &runner)
                    .unwrap_err()
                    .contains("invalid environment override")
            );
            runner.set_env_err(EnvVar::Path, "bad path env");
            assert_eq!(verus_env(dir.path(), &runner).unwrap_err(), "bad path env");
            runner.set_env(EnvVar::Path, "/usr/bin");
            runner.set_env_err(EnvVar::VerusZ3Path, "bad z3 env");
            assert_eq!(verus_env(dir.path(), &runner).unwrap_err(), "bad z3 env");
        }
    }

    mod temp_entry_name {
        mod try_new {
            use super::super::super::TempEntryName;

            #[test]
            fn accepts_safe_names_and_rejects_parent_segments_and_separators() {
                assert!(TempEntryName::try_new("verin-llvm-cov-42.json".to_owned()).is_ok());
                assert!(TempEntryName::try_new("mutants-tmp-99".to_owned()).is_ok());
                for bad in
                    ["", ".", "..", "a/b", "/etc/passwd", "../escape", "a\\b", "a:b", "bad name"]
                {
                    assert!(
                        TempEntryName::try_new(bad.to_owned()).is_err(),
                        "should reject `{bad}`"
                    );
                }
                assert!(TempEntryName::try_new("a".repeat(129)).is_err());
            }
        }
    }

    mod toolchain_name {
        mod try_new {
            use super::super::super::ToolchainName;

            #[test]
            fn accepts_valid_toolchains_and_rejects_whitespace_or_empty() {
                assert!(ToolchainName::try_new("nightly-2026-12-09".to_owned()).is_ok());
                assert!(ToolchainName::try_new("1.100.1".to_owned()).is_ok());
                assert!(ToolchainName::try_new("bad toolchain".to_owned()).is_err());
                assert!(ToolchainName::try_new(String::new()).is_err());
            }
        }
    }

    mod env_value {
        mod try_new {
            use super::super::super::EnvValue;

            #[test]
            fn rejects_empty_and_accepts_non_empty_values() {
                assert!(EnvValue::try_new(String::new()).is_err());
                assert!(EnvValue::try_new("1.100.1".to_owned()).is_ok());
            }
        }
    }

    mod temp_file_guard {
        mod in_system_temp {
            use super::super::super::{TempEntryName, TempFileGuard};

            #[test]
            fn anchors_file_under_system_temp_and_removes_on_drop() {
                let name = TempEntryName::try_new(format!(
                    "verin_cmd_test_file_{}.tmp",
                    std::process::id()
                ))
                .unwrap();
                let path = {
                    let guard = TempFileGuard::in_system_temp(&name).unwrap();
                    let parent = std::path::absolute(std::env::temp_dir()).unwrap();
                    assert_eq!(guard.path().parent(), Some(parent.as_path()));
                    std::fs::write(guard.path(), "ok").unwrap();
                    assert!(guard.path().exists());
                    guard.path().to_path_buf()
                };
                assert!(!path.exists());
            }
        }
        mod in_system_temp_pid_json {
            use super::super::super::{TempFileGuard, TempFilePrefix};

            #[test]
            fn anchors_pid_json_under_system_temp_and_cleans_up() {
                let path = {
                    let guard =
                        TempFileGuard::in_system_temp_pid_json(TempFilePrefix::LlvmCov).unwrap();
                    let parent = std::path::absolute(std::env::temp_dir()).unwrap();
                    assert_eq!(guard.path().parent(), Some(parent.as_path()));
                    assert!(guard.path().to_string_lossy().ends_with(".json"));
                    std::fs::write(guard.path(), "{}").unwrap();
                    guard.path().to_path_buf()
                };
                assert!(!path.exists());
            }
        }
    }

    mod temp_dir_guard {
        mod create_under_pid {
            use super::super::super::{TempDirGuard, TempDirPrefix};

            #[test]
            fn creates_pid_dir_and_cleans_up_on_drop_and_fails_on_file_parent() {
                let path = {
                    let guard = TempDirGuard::create_under_pid(
                        &std::env::temp_dir(),
                        TempDirPrefix::MutantsTmp,
                    )
                    .unwrap();
                    assert!(guard.path().is_dir());
                    guard.path().to_path_buf()
                };
                assert!(!path.exists());

                let blocker = std::env::temp_dir()
                    .join(format!("verin_cmd_pid_blocker_{}", std::process::id()));
                std::fs::write(&blocker, "file").unwrap();
                let err = TempDirGuard::create_under_pid(&blocker, TempDirPrefix::MutantsTmp)
                    .err()
                    .unwrap();
                drop(std::fs::remove_file(&blocker));
                assert!(err.contains("failed to create temp dir"));
            }
        }
        mod create_under {
            use super::super::super::{TempDirGuard, TempEntryName};

            #[test]
            fn scratch_ownership() {
                crate::cmd::check_scratch_ownership("scratch");
            }

            #[test]
            fn creates_directory_under_parent_removes_on_drop_and_fails_on_file_parent() {
                let name =
                    TempEntryName::try_new(format!("verin_cmd_test_dir_{}", std::process::id()))
                        .unwrap();
                let path = {
                    let guard = TempDirGuard::create_under(&std::env::temp_dir(), &name).unwrap();
                    let parent = std::path::absolute(std::env::temp_dir()).unwrap();
                    assert_eq!(guard.path().parent(), Some(parent.as_path()));
                    assert!(guard.path().is_dir());
                    guard.path().to_path_buf()
                };
                assert!(!path.exists());

                let blocker =
                    std::env::temp_dir().join(format!("verin_cmd_blocker_{}", std::process::id()));
                std::fs::write(&blocker, "file").unwrap();
                let err = TempDirGuard::create_under(&blocker, &name).err().unwrap();
                drop(std::fs::remove_file(&blocker));
                assert!(err.contains("failed to create temp dir"));
            }
        }
    }
}

#[cfg(test)]
fn check_scratch_ownership(value: &str) {
    let root = crate::cmd::test_support::create_valid_fixture_repo("owner");
    let base = root.path().join("new-parent");
    let name = TempEntryName::try_new(value.to_string()).unwrap();
    let first = TempDirGuard::create_under(&base, &name).unwrap();
    let marker = first.path().join("old.rs");
    fs::write(&marker, "old").unwrap();
    let second = TempDirGuard::create_under(&base, &name).unwrap();
    assert_ne!(first.path(), second.path());
    assert!(!second.path().join("old.rs").exists());
    let fresh = second.path().to_owned();
    drop(second);
    assert!(!fresh.exists());
    assert_eq!(fs::read_to_string(marker).unwrap(), "old");
    let report = base.join(format!("{value}.json"));
    fs::write(&report, "prior").unwrap();
    let guard = TempFileGuard::create(&base, value, ".json").unwrap();
    assert_ne!(guard.path(), report);
    assert_eq!(guard.path().extension().unwrap(), "json");
    assert_eq!(fs::read(guard.path()).unwrap(), b"");
    let reserved = guard.path().to_owned();
    let failed_read = |owned: TempFileGuard| fs::read(owned.path().join("not-a-directory"));
    assert!(failed_read(guard).is_err());
    assert!(!reserved.exists());
    assert_eq!(fs::read_to_string(&report).unwrap(), "prior");
    assert!(TempFileGuard::create(&report, "blocked", ".json").is_err());

    // Subprocesses may run in another working directory, so relative paths are resolved.
    let to_root: PathBuf = env::current_dir().unwrap().components().skip(1).map(|_| "..").collect();
    let relative = to_root.join(base.strip_prefix("/").unwrap());
    let guard = TempFileGuard::create(&relative, value, ".json").unwrap();
    assert!(guard.path().is_absolute());
    assert_eq!(guard.as_str(), guard.path().to_str().unwrap());
    assert_eq!(fs::read_dir(&base).unwrap().count(), 3);
    let empty = TempFileGuard::create(Path::new(""), value, ".json").map(drop).unwrap_err();
    assert!(empty.contains("invalid temp dir"));
    let raw = <std::ffi::OsStr as std::os::unix::ffi::OsStrExt>::from_bytes(b"/bad\xff");
    let lossy = TempFileGuard::create(Path::new(raw), value, ".json").map(drop).unwrap_err();
    assert!(lossy.contains("not valid UTF-8"));
}

#[cfg(test)]
mod proptests {
    mod extra_args {
        mod parse {
            use proptest::prelude::*;

            use super::super::super::ExtraArgs;

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn roundtrips_any_bounded_non_empty_args(expected in any::<ExtraArgs>()) {
                    let items: Vec<String> =
                        expected.as_inner().iter().map(|a| a.as_inner().clone()).collect();
                    let parsed = ExtraArgs::parse(&items).unwrap();
                    let mut out = Vec::new();
                    parsed.extend_strings(&mut out);
                    prop_assert_eq!(out, items);
                    prop_assert!(ExtraArgs::parse(&[String::new()]).is_err());
                    prop_assert!(ExtraArgs::parse(&vec!["x".to_owned(); 129]).is_err());
                }
            }
        }

        mod extend_strings {
            use proptest::prelude::*;

            use super::super::super::{CliArg, ExtraArgs};

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn preserves_existing_prefix_and_appends_parsed_args(
                    prefix in verin::testing::bounded_vec_strategy::<CliArg>(0, 4),
                    parsed in any::<ExtraArgs>(),
                ) {
                    let prefix: Vec<String> =
                        prefix.into_iter().map(CliArg::into_inner).collect();
                    let mut out = prefix.clone();
                    parsed.extend_strings(&mut out);
                    let mut expected = prefix;
                    expected.extend(parsed.as_inner().iter().map(|a| a.as_inner().clone()));
                    prop_assert_eq!(out, expected);
                }
            }
        }
    }

    mod env_arg {
        mod as_str {
            use std::path::PathBuf;

            use proptest::prelude::*;

            use super::super::super::{
                EnvArg, EnvValue, RepoRelPath, StaticEnvValue, ToolchainName,
            };

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn formats_static_owned_and_dir_variants(
                    member in any::<StaticEnvValue>(),
                    owned in any::<EnvValue>(),
                    tc in any::<ToolchainName>(),
                    rel in any::<RepoRelPath>(),
                ) {
                    let dir = format!("/{}", rel.as_inner());
                    let static_arg = EnvArg::Static(member);
                    let static_str = static_arg.as_str();
                    prop_assert_eq!(static_str.as_ref(), member.as_str());
                    let expected = owned.as_inner().clone();
                    let owned_arg = EnvArg::Owned(owned);
                    let owned_str = owned_arg.as_str();
                    prop_assert_eq!(owned_str.as_ref(), expected.as_str());
                    let expected_tc = tc.as_inner().clone();
                    let tc_arg = EnvArg::Toolchain(tc);
                    let tc_str = tc_arg.as_str();
                    prop_assert_eq!(tc_str.as_ref(), expected_tc.as_str());
                    let dir_arg = EnvArg::Dir(PathBuf::from(&dir));
                    let dir_str = dir_arg.as_str();
                    prop_assert_eq!(dir_str.as_ref(), dir.as_str());
                }
            }
        }
    }

    mod program {
        mod as_str {
            use proptest::prelude::*;

            use super::super::super::{ExecutablePath, Program, Tool};

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn returns_exact_custom_or_tool_string(
                    exec in any::<ExecutablePath>(),
                    tool in any::<Tool>(),
                ) {
                    let expected = exec.as_inner().clone();
                    let custom = Program::Custom(exec);
                    prop_assert_eq!(custom.as_str(), expected.as_str());
                    let prog = Program::Tool(tool);
                    prop_assert_eq!(prog.as_str(), tool.as_str());
                }
            }
        }
    }

    mod parse_repo_rel_path {
        use std::path::Path;

        use proptest::prelude::*;

        use super::super::{RepoRelPath, parse_repo_rel_path};

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn accepts_clean_descendants_and_rejects_external_or_empty_paths(
                rel_in in any::<RepoRelPath>(),
            ) {
                let root = Path::new("/repo");
                let inside = root.join(rel_in.as_inner());
                let rel = parse_repo_rel_path(root, &inside).unwrap();
                prop_assert_eq!(&rel, &rel_in);

                let outside = Path::new("/other").join(rel.as_inner());
                prop_assert!(parse_repo_rel_path(root, &outside).unwrap_err().contains("outside"));
                prop_assert!(parse_repo_rel_path(root, root).unwrap_err().contains("invalid"));
            }
        }
    }

    mod parse_env_var_result {
        use std::env::VarError;
        use std::ffi::OsString;
        #[cfg(unix)]
        use std::os::unix::ffi::OsStringExt;

        use proptest::prelude::*;

        use super::super::{EnvValue, EnvVar, parse_env_var_result};

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn classifies_all_env_var_outcomes(
                var in any::<EnvVar>(),
                val in any::<EnvValue>(),
            ) {
                prop_assert_eq!(parse_env_var_result(var, Ok(String::new())), Ok(None));
                let ok = parse_env_var_result(var, Ok(val.as_inner().clone())).unwrap().unwrap();
                prop_assert_eq!(ok, val);
                prop_assert!(parse_env_var_result(var, Ok("a".repeat(65_537))).is_err());
                prop_assert_eq!(parse_env_var_result(var, Err(VarError::NotPresent)), Ok(None));
                #[cfg(unix)]
                let bad = OsString::from_vec(vec![0xff]);
                #[cfg(not(unix))]
                let bad = OsString::from("bad");
                prop_assert!(parse_env_var_result(var, Err(VarError::NotUnicode(bad))).is_err());
            }
        }
    }

    mod system_runner {
        mod command_runner {
            fn command_input() -> impl proptest::strategy::Strategy<Value = String> {
                proptest::string::string_regex("[a-z0-9]{1,12}").expect("valid pattern")
            }

            mod run_status {
                use std::path::Path;

                use proptest::prelude::*;

                use super::super::super::super::{
                    CommandRunner, EnvArg, EnvValue, EnvVar, ExecutablePath, Program, StdinMode,
                    SystemRunner,
                };

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 8,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn honors_env_unset_stdin_cwd_exit_code_and_spawn_errors(
                        val in super::command_input(),
                    ) {
                        let mut runner = SystemRunner;
                        let sh = Program::Custom(
                            ExecutablePath::try_new("/bin/sh".to_owned()).unwrap(),
                        );
                        let env_v = EnvArg::Owned(EnvValue::try_new(val.clone()).unwrap());
                        let script = format!(
                            "test \"$RUSTDOCFLAGS\" = {val} && test -z \"${{TMPDIR:-}}\" && test . -ef /tmp && test /dev/fd/0 -ef /dev/null"
                        );
                        prop_assert!(
                            runner
                                .run_status(
                                    &sh,
                                    &["-c", &script],
                                    &[(EnvVar::RustdocFlags, env_v)],
                                    &[EnvVar::TmpDir],
                                    StdinMode::Null,
                                    Some(Path::new("/tmp")),
                                )
                                .is_ok()
                        );
                        prop_assert!(
                            runner
                                .run_status(&sh, &["-c", "exit 0"], &[], &[], StdinMode::Inherit, None)
                                .is_ok()
                        );
                        prop_assert!(
                            runner
                                .run_status(&sh, &["-c", "exit 1"], &[], &[], StdinMode::Null, None)
                                .unwrap_err()
                                .contains("exited with status")
                        );
                        let missing = Program::Custom(
                            ExecutablePath::try_new("/nonexistent/verin-missing-bin".to_owned())
                                .unwrap(),
                        );
                        prop_assert!(
                            runner
                                .run_status(&missing, &[], &[], &[], StdinMode::Null, None)
                                .unwrap_err()
                                .contains("failed to spawn")
                        );
                    }
                }
            }

            mod run_output {
                use std::path::Path;

                use proptest::prelude::*;

                use super::super::super::super::{
                    CommandRunner, EnvArg, EnvValue, EnvVar, ExecutablePath, Program, SystemRunner,
                };

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 8,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn captures_stdout_stderr_and_spawn_errors(val in super::command_input()) {
                        let mut runner = SystemRunner;
                        let sh = Program::Custom(
                            ExecutablePath::try_new("/bin/sh".to_owned()).unwrap(),
                        );
                        let env_v = EnvArg::Owned(EnvValue::try_new(val.clone()).unwrap());
                        let ok = runner
                            .run_output(
                                &sh,
                                &[
                                    "-c",
                                    "test . -ef /tmp && printf '%s' \"$RUSTDOCFLAGS\"; printf 'e' >&2",
                                ],
                                &[(EnvVar::RustdocFlags, env_v)],
                                Some(Path::new("/tmp")),
                            )
                            .unwrap();
                        prop_assert!(ok.success);
                        prop_assert_eq!(ok.stdout, val);
                        prop_assert_eq!(ok.stderr, "e");

                        let fail = runner.run_output(&sh, &["-c", "exit 1"], &[], None).unwrap();
                        prop_assert!(!fail.success);

                        let missing = Program::Custom(
                            ExecutablePath::try_new("/nonexistent/verin-missing-bin".to_owned())
                                .unwrap(),
                        );
                        prop_assert!(runner.run_output(&missing, &[], &[], None).is_err());
                    }
                }
            }

            mod run_stdin_program {
                use proptest::prelude::*;

                use super::super::super::super::{
                    CommandRunner, ExecutablePath, Program, SystemRunner,
                };

                #[test]
                fn failed_write() {
                    use proptest::test_runner::{Config, TestRunner};
                    let mut runner = TestRunner::new(Config {
                        cases: 8,
                        max_local_rejects: 0,
                        max_global_rejects: 0,
                        failure_persistence: None,
                        ..Config::default()
                    });
                    runner
                        .run(&"[a-z\n]{1,300}", |value| {
                            crate::cmd::check_failed_write(&value);
                            Ok(())
                        })
                        .unwrap();
                }

                proptest! {
                    #![proptest_config(proptest::test_runner::Config {
                        cases: 8,
                        failure_persistence: None,
                        ..proptest::test_runner::Config::default()
                    })]

                    #[test]
                    fn pipes_stdin_and_combines_failure_streams(payload in super::command_input()) {
                        let mut runner = SystemRunner;
                        let sh = Program::Custom(
                            ExecutablePath::try_new("/bin/sh".to_owned()).unwrap(),
                        );
                        let check = format!("test \"$(cat)\" = {payload}");
                        prop_assert!(runner.run_stdin_program(&sh, &["-c", &check], &payload).is_ok());

                        let out_only = runner
                            .run_stdin_program(&sh, &["-c", "printf 'o\\n'; exit 1"], "")
                            .unwrap_err();
                        prop_assert_eq!(out_only, "o");
                        let err_only = runner
                            .run_stdin_program(&sh, &["-c", "printf 'e\\n' >&2; exit 1"], "")
                            .unwrap_err();
                        prop_assert_eq!(err_only, "e");
                        let both = runner
                            .run_stdin_program(
                                &sh,
                                &["-c", "printf 'o\\n'; printf 'e\\n' >&2; exit 1"],
                                "",
                            )
                            .unwrap_err();
                        prop_assert_eq!(both, "o\ne");
                        let empty =
                            runner.run_stdin_program(&sh, &["-c", "exit 1"], "").unwrap_err();
                        prop_assert_eq!(empty, "");

                        let missing = Program::Custom(
                            ExecutablePath::try_new("/nonexistent/verin-missing-bin".to_owned())
                                .unwrap(),
                        );
                        prop_assert!(runner.run_stdin_program(&missing, &[], "").is_err());
                    }
                }
            }
        }
    }

    mod verus_env {
        use std::fs;

        use proptest::prelude::*;

        use super::super::test_support::FakeRunner;
        use super::super::{EnvVar, TempDirGuard, TempEntryName, verus_env};

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 16,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn resolves_verus_env_with_all_path_and_z3_combinations(
                id in 0u32..100_000u32,
                tool_dir in any::<super::super::VerusToolDir>(),
            ) {
                let name = TempEntryName::try_new(format!(
                    "verin_prop_verus_env_{}_{id}",
                    std::process::id()
                ))
                .unwrap();
                let dir = TempDirGuard::create_under(&std::env::temp_dir(), &name).unwrap();
                let mut runner = FakeRunner::default();
                prop_assert!(verus_env(dir.path(), &runner).unwrap().is_empty());

                let vdir = dir.path().join(tool_dir.as_str());
                fs::create_dir_all(&vdir).unwrap();

                let empty_env = verus_env(dir.path(), &runner).unwrap();
                let empty_path = empty_env[0].1.as_str();
                let empty_z3 = empty_env[1].1.as_str();
                prop_assert_eq!(empty_path.as_ref(), vdir.display().to_string());
                prop_assert_eq!(empty_z3.as_ref(), vdir.join("z3").display().to_string());

                runner.set_env(EnvVar::Path, "/bin");
                runner.set_env(EnvVar::VerusZ3Path, "/opt/z3");
                let set_env = verus_env(dir.path(), &runner).unwrap();
                let set_path = set_env[0].1.as_str();
                let set_z3 = set_env[1].1.as_str();
                prop_assert_eq!(set_path.as_ref(), format!("{}:/bin", vdir.display()));
                prop_assert_eq!(set_z3.as_ref(), "/opt/z3");

                runner.set_env(EnvVar::Path, &"a".repeat(65_536));
                prop_assert!(verus_env(dir.path(), &runner).is_err());
                runner.set_env_err(EnvVar::Path, "err");
                prop_assert!(verus_env(dir.path(), &runner).is_err());
                runner.set_env(EnvVar::Path, "/bin");
                runner.set_env_err(EnvVar::VerusZ3Path, "err");
                prop_assert!(verus_env(dir.path(), &runner).is_err());
            }
        }
    }

    mod temp_entry_name {
        mod try_new {
            use proptest::prelude::*;

            use super::super::super::TempEntryName;

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn accepts_safe_ascii_names_and_rejects_slash_containing_names(
                    good in any::<TempEntryName>(),
                    stem in proptest::string::string_regex("[a-zA-Z0-9]{1,8}")
                        .expect("valid pattern"),
                    ext in proptest::string::string_regex("[a-z0-9]{1,8}").expect("valid pattern"),
                ) {
                    prop_assert_eq!(TempEntryName::try_new(good.as_inner().clone()).unwrap(), good);
                    let bad = format!("{stem}/{ext}");
                    prop_assert!(TempEntryName::try_new(bad).is_err());
                }
            }
        }
    }

    mod toolchain_name {
        mod try_new {
            use proptest::prelude::*;

            use super::super::super::ToolchainName;

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn accepts_valid_channel_names_and_rejects_spaces(
                    good in any::<ToolchainName>(),
                    major in 1u8..=9u8,
                    minor in 0u8..=99u8,
                    patch in 0u8..=9u8,
                ) {
                    prop_assert_eq!(ToolchainName::try_new(good.as_inner().clone()).unwrap(), good);
                    let bad = format!("{major}.{minor} {patch}");
                    prop_assert!(ToolchainName::try_new(bad).is_err());
                }
            }
        }
    }

    mod env_value {
        mod try_new {
            use proptest::prelude::*;

            use super::super::super::EnvValue;

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn accepts_non_empty_bounded_values(expected in any::<EnvValue>()) {
                    let env = EnvValue::try_new(expected.as_inner().clone()).unwrap();
                    prop_assert_eq!(env, expected);
                }
            }
        }
    }

    mod temp_file_guard {
        mod in_system_temp {
            use proptest::prelude::*;

            use super::super::super::{TempEntryName, TempFileGuard};

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 16,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn anchors_under_temp_dir_and_removes_file_on_drop(id in 0u32..100_000u32) {
                    let name = TempEntryName::try_new(format!(
                        "verin_prop_file_{}_{id}.tmp",
                        std::process::id()
                    ))
                    .unwrap();
                    let temp_dir = std::path::absolute(std::env::temp_dir()).unwrap();
                    let path = {
                        let guard = TempFileGuard::in_system_temp(&name).unwrap();
                        prop_assert_eq!(guard.path().parent(), Some(temp_dir.as_path()));
                        std::fs::write(guard.path(), "ok").unwrap();
                        guard.path().to_path_buf()
                    };
                    prop_assert!(!path.exists());
                }
            }
        }

        mod in_system_temp_pid_json {
            use proptest::prelude::*;

            use super::super::super::{TempFileGuard, TempFilePrefix};

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 8,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn anchors_pid_json_for_any_prefix(prefix in any::<TempFilePrefix>()) {
                    let temp_dir = std::path::absolute(std::env::temp_dir()).unwrap();
                    let path = {
                        let guard = TempFileGuard::in_system_temp_pid_json(prefix).unwrap();
                        prop_assert_eq!(guard.path().parent(), Some(temp_dir.as_path()));
                        std::fs::write(guard.path(), "{}").unwrap();
                        guard.path().to_path_buf()
                    };
                    prop_assert!(!path.exists());
                }
            }
        }
    }

    mod temp_dir_guard {
        mod create_under_pid {
            use proptest::prelude::*;

            use super::super::super::{TempDirGuard, TempDirPrefix};

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 8,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn creates_pid_dir_for_any_prefix_and_rejects_file_parent(
                    prefix in any::<TempDirPrefix>(),
                    id in 0u32..100_000u32,
                ) {
                    let path = {
                        let guard =
                            TempDirGuard::create_under_pid(&std::env::temp_dir(), prefix).unwrap();
                        prop_assert!(guard.path().is_dir());
                        guard.path().to_path_buf()
                    };
                    prop_assert!(!path.exists());

                    let blocker = std::env::temp_dir()
                        .join(format!("verin_prop_pid_blocker_{}_{id}", std::process::id()));
                    std::fs::write(&blocker, "file").unwrap();
                    let res = TempDirGuard::create_under_pid(&blocker, prefix);
                    drop(std::fs::remove_file(&blocker));
                    prop_assert!(res.is_err());
                }
            }
        }
        mod create_under {
            use proptest::prelude::*;

            use super::super::super::{TempDirGuard, TempEntryName};

            #[test]
            fn scratch_ownership() {
                use proptest::test_runner::{Config, TestRunner};
                let mut runner = TestRunner::new(Config {
                    cases: 12,
                    max_local_rejects: 0,
                    max_global_rejects: 0,
                    failure_persistence: None,
                    ..Config::default()
                });
                runner
                    .run(&("[a-z]{1,10}"), |value| {
                        crate::cmd::check_scratch_ownership(&value);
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
                fn creates_cleans_up_and_rejects_file_parent(id in 0u32..100_000u32) {
                    let name = TempEntryName::try_new(format!(
                        "verin_prop_dir_{}_{id}",
                        std::process::id()
                    ))
                    .unwrap();
                    let path = {
                        let guard =
                            TempDirGuard::create_under(&std::env::temp_dir(), &name).unwrap();
                        prop_assert!(guard.path().is_dir());
                        guard.path().to_path_buf()
                    };
                    prop_assert!(!path.exists());

                    let blocker = std::env::temp_dir()
                        .join(format!("verin_prop_blocker_{}_{id}", std::process::id()));
                    std::fs::write(&blocker, "file").unwrap();
                    let res = TempDirGuard::create_under(&blocker, &name);
                    drop(std::fs::remove_file(&blocker));
                    prop_assert!(res.is_err());
                }
            }
        }
    }
}
