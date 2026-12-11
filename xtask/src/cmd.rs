//! Subprocess execution, Verus toolchain discovery, bounded CLI/path domain
//! types, and RAII temp cleanup helpers.

use std::env;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Repo-relative normalized path (`1..=256` bytes, no leading `/`, `.`, `..`,
/// `\`, `:`, or control characters).
#[verin::domain(normal_relative_path, bytes(1..=256))]
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct RepoRelPath(String);

/// Single-segment temporary file or directory entry name (`1..=128` bytes,
/// no `/` separator or traversal segments).
#[verin::domain(
    normal_relative_path,
    bytes(1..=128),
    each_char(ascii_alphanumeric | '-' | '_' | '.')
)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TempEntryName(String);

/// Bounded Rustup toolchain channel name (e.g. `1.85.0`, `nightly-2026-12-09`).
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
    #[verin(wire = "git")]
    Git,
    #[verin(wire = "mado")]
    Mado,
    #[verin(wire = "just")]
    Just,
    #[verin(wire = "shellcheck")]
    Shellcheck,
    #[verin(wire = "shfmt")]
    Shfmt,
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

/// Reads a bounded environment override for `var`, returning `None` when unset or empty.
pub fn read_env_value(var: EnvVar) -> Result<Option<EnvValue>, String> {
    match env::var(var.as_str()) {
        Ok(raw) if raw.is_empty() => Ok(None),
        Ok(raw) => EnvValue::try_new(raw)
            .map(Some)
            .map_err(|e| format!("invalid value for `{}`: {e}", var.as_str())),
        Err(env::VarError::NotPresent) => Ok(None),
        Err(env::VarError::NotUnicode(_)) => {
            Err(format!("environment variable `{}` is not valid UTF-8", var.as_str()))
        }
    }
}

/// RAII cleanup guard for a single temporary file inside `std::env::temp_dir()`.
pub struct TempFileGuard {
    path: PathBuf,
}

impl TempFileGuard {
    /// Creates a guard for a validated single-segment entry inside `std::env::temp_dir()`.
    pub fn in_system_temp(name: &TempEntryName) -> Self {
        Self { path: env::temp_dir().join(name.as_inner()) }
    }

    /// Returns the guarded path.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        drop(fs::remove_file(&self.path));
    }
}

/// RAII cleanup guard for a single temporary directory anchored under a parent directory.
pub struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    /// Creates `base/<name>` and removes only that child directory on drop.
    pub fn create_under(base: &Path, name: &TempEntryName) -> Result<Self, String> {
        let path = base.join(name.as_inner());
        fs::create_dir_all(&path)
            .map_err(|e| format!("failed to create temp dir {}: {e}", path.display()))?;
        Ok(Self { path })
    }

    /// Returns the guarded directory path.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.path));
    }
}

/// Runs `program` with configured stdio and returns an error on non-zero exit.
pub fn run_status<S: AsRef<str>>(
    program: &Program,
    args: &[S],
    envs: &[(EnvVar, EnvValue)],
    unset_envs: &[EnvVar],
    stdin: StdinMode,
    cwd: Option<&Path>,
) -> Result<(), String> {
    let name = program.as_str();
    let mut cmd = Command::new(name);
    for arg in args {
        cmd.arg(arg.as_ref());
    }
    for key in unset_envs {
        cmd.env_remove(key.as_str());
    }
    for (k, v) in envs {
        cmd.env(k.as_str(), v.as_inner());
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

/// Runs `program` and captures stdout and stderr into a named [`CommandOutput`].
pub fn run_output<S: AsRef<str>>(
    program: &Program,
    args: &[S],
    envs: &[(EnvVar, EnvValue)],
    cwd: Option<&Path>,
) -> Result<CommandOutput, String> {
    let name = program.as_str();
    let mut cmd = Command::new(name);
    for arg in args {
        cmd.arg(arg.as_ref());
    }
    for (k, v) in envs {
        cmd.env(k.as_str(), v.as_inner());
    }
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    let output = cmd.output().map_err(|e| format!("failed to spawn `{name}`: {e}"))?;
    Ok(CommandOutput {
        success: output.status.success(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    })
}

/// Runs `tool` with piped `stdin_data` and returns an error with combined output on failure.
pub fn run_stdin_tool(tool: Tool, args: &[&str], stdin_data: &str) -> Result<(), String> {
    let name = tool.as_str();
    let mut child = Command::new(name)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("failed to spawn `{name}`: {e}"))?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(stdin_data.as_bytes())
            .map_err(|e| format!("failed writing stdin to `{name}`: {e}"))?;
    }

    let output =
        child.wait_with_output().map_err(|e| format!("failed waiting for `{name}`: {e}"))?;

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

/// Returns environment overrides prepending a local `.tools/verus-*` directory
/// (if present) and setting `VERUS_Z3_PATH`.
pub fn verus_env(repo_root: &Path) -> Result<Vec<(EnvVar, EnvValue)>, String> {
    let Some(dir) =
        VerusToolDir::members().iter().map(|d| repo_root.join(d.as_str())).find(|p| p.is_dir())
    else {
        return Ok(Vec::new());
    };

    let mut envs = Vec::new();
    let current_path = env::var(EnvVar::Path.as_str()).unwrap_or_default();
    let new_path = if current_path.is_empty() {
        dir.display().to_string()
    } else {
        format!("{}:{current_path}", dir.display())
    };
    envs.push((
        EnvVar::Path,
        EnvValue::try_new(new_path).map_err(|e| format!("invalid PATH override: {e}"))?,
    ));

    let z3 = match read_env_value(EnvVar::VerusZ3Path)? {
        Some(existing) => existing,
        None => EnvValue::try_new(dir.join("z3").display().to_string())
            .map_err(|e| format!("invalid VERUS_Z3_PATH: {e}"))?,
    };
    envs.push((EnvVar::VerusZ3Path, z3));
    Ok(envs)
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
        fn accepts_descendant_paths_and_rejects_outside_paths() {
            let root = Path::new("/repo");
            assert_eq!(
                parse_repo_rel_path(root, Path::new("/repo/src/lib.rs")).unwrap(),
                RepoRelPath::try_new("src/lib.rs".to_owned()).unwrap()
            );
            assert!(parse_repo_rel_path(root, Path::new("/other/src/lib.rs")).is_err());
        }
    }

    mod temp_entry_name {
        mod try_new {
            use super::super::super::TempEntryName;

            #[test]
            fn accepts_safe_names_and_rejects_traversal_and_separators() {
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
                assert!(ToolchainName::try_new("1.85.0".to_owned()).is_ok());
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
                    let guard = TempFileGuard::in_system_temp(&name);
                    assert_eq!(guard.path().parent(), Some(std::env::temp_dir().as_path()));
                    std::fs::write(guard.path(), "ok").unwrap();
                    assert!(guard.path().exists());
                    guard.path().to_path_buf()
                };
                assert!(!path.exists());
            }
        }
    }

    mod temp_dir_guard {
        mod create_under {
            use super::super::super::{TempDirGuard, TempEntryName};

            #[test]
            fn creates_directory_under_parent_and_removes_on_drop() {
                let name =
                    TempEntryName::try_new(format!("verin_cmd_test_dir_{}", std::process::id()))
                        .unwrap();
                let path = {
                    let guard = TempDirGuard::create_under(&std::env::temp_dir(), &name).unwrap();
                    assert_eq!(guard.path().parent(), Some(std::env::temp_dir().as_path()));
                    assert!(guard.path().is_dir());
                    guard.path().to_path_buf()
                };
                assert!(!path.exists());
            }
        }
    }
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
                fn roundtrips_any_bounded_non_empty_args(
                    items in prop::collection::vec("[a-zA-Z0-9._=-]{1,32}", 0..=16),
                ) {
                    let parsed = ExtraArgs::parse(&items).unwrap();
                    let mut out = Vec::new();
                    parsed.extend_strings(&mut out);
                    prop_assert_eq!(out, items);
                }
            }
        }

        mod extend_strings {
            use proptest::prelude::*;

            use super::super::super::ExtraArgs;

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn preserves_existing_prefix_and_appends_parsed_args(
                    prefix in prop::collection::vec("[a-z0-9-]{1,12}", 0..=4),
                    extra in prop::collection::vec("[a-z0-9-]{1,12}", 0..=8),
                ) {
                    let parsed = ExtraArgs::parse(&extra).unwrap();
                    let mut out = prefix.clone();
                    parsed.extend_strings(&mut out);
                    let mut expected = prefix;
                    expected.extend(extra);
                    prop_assert_eq!(out, expected);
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
                fn returns_exact_custom_or_tool_string(path in "/[a-z0-9/_-]{1,40}") {
                    let exec = ExecutablePath::try_new(path.clone()).unwrap();
                    let custom = Program::Custom(exec);
                    prop_assert_eq!(custom.as_str(), path.as_str());
                    for &tool in Tool::members() {
                        let prog = Program::Tool(tool);
                        prop_assert_eq!(prog.as_str(), tool.as_str());
                    }
                }
            }
        }
    }

    mod parse_repo_rel_path {
        use std::path::Path;

        use proptest::prelude::*;

        use super::super::parse_repo_rel_path;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn accepts_clean_descendants_and_rejects_external_paths(
                dir in "[a-z][a-z0-9_-]{0,12}",
                file in "[a-z][a-z0-9_-]{0,12}\\.rs",
            ) {
                let root = Path::new("/repo");
                let inside = root.join(&dir).join(&file);
                let rel = parse_repo_rel_path(root, &inside).unwrap();
                prop_assert_eq!(rel.as_inner(), &format!("{dir}/{file}"));

                let outside = Path::new("/other").join(&dir).join(&file);
                prop_assert!(parse_repo_rel_path(root, &outside).is_err());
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
                    stem in "[a-zA-Z0-9][a-zA-Z0-9_-]{0,24}",
                    ext in "[a-z0-9]{1,8}",
                ) {
                    let good = format!("{stem}.{ext}");
                    prop_assert!(TempEntryName::try_new(good).is_ok());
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
                    major in 1u8..=9u8,
                    minor in 0u8..=99u8,
                    patch in 0u8..=9u8,
                ) {
                    let good = format!("{major}.{minor}.{patch}");
                    prop_assert!(ToolchainName::try_new(good).is_ok());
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
                fn accepts_non_empty_bounded_values(val in "[a-zA-Z0-9/._:-]{1,64}") {
                    let env = EnvValue::try_new(val.clone()).unwrap();
                    prop_assert_eq!(env.as_inner(), &val);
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
                    let temp_dir = std::env::temp_dir();
                    let path = {
                        let guard = TempFileGuard::in_system_temp(&name);
                        prop_assert_eq!(guard.path().parent(), Some(temp_dir.as_path()));
                        std::fs::write(guard.path(), "ok").unwrap();
                        guard.path().to_path_buf()
                    };
                    prop_assert!(!path.exists());
                }
            }
        }
    }

    mod temp_dir_guard {
        mod create_under {
            use proptest::prelude::*;

            use super::super::super::{TempDirGuard, TempEntryName};

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 16,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn creates_and_cleans_up_temp_directory(id in 0u32..100_000u32) {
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
                }
            }
        }
    }
}
