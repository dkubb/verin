//! Subprocess execution, Verus toolchain discovery, and RAII temp cleanup helpers.

use std::env;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// RAII cleanup guard for a temporary file.
pub struct TempFileGuard {
    path: PathBuf,
}

impl TempFileGuard {
    /// Creates a guard that removes `path` on drop.
    pub fn new(path: PathBuf) -> Self {
        Self { path }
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

/// RAII cleanup guard for a temporary directory.
pub struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    /// Creates `path` (recursively) and removes it on drop.
    pub fn create(path: PathBuf) -> Result<Self, String> {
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

/// Runs `program` with inherited stdio and returns an error on non-zero exit.
pub fn run_status<S: AsRef<str>>(
    program: &str,
    args: &[S],
    envs: &[(&str, String)],
    unset_envs: &[&str],
    cwd: Option<&Path>,
) -> Result<(), String> {
    let mut cmd = Command::new(program);
    for arg in args {
        cmd.arg(arg.as_ref());
    }
    for key in unset_envs {
        cmd.env_remove(key);
    }
    for (k, v) in envs {
        cmd.env(k, v);
    }
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    let status = cmd.status().map_err(|e| format!("failed to spawn `{program}`: {e}"))?;
    if status.success() { Ok(()) } else { Err(format!("`{program}` exited with status {status}")) }
}

/// Runs `program` and captures stdout and stderr separately.
pub fn run_output<S: AsRef<str>>(
    program: &str,
    args: &[S],
    envs: &[(&str, String)],
    cwd: Option<&Path>,
) -> Result<(bool, String, String), String> {
    let mut cmd = Command::new(program);
    for arg in args {
        cmd.arg(arg.as_ref());
    }
    for (k, v) in envs {
        cmd.env(k, v);
    }
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    let output = cmd.output().map_err(|e| format!("failed to spawn `{program}`: {e}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    Ok((output.status.success(), stdout, stderr))
}

/// Runs `program` with piped `stdin_data` and returns an error with combined output on failure.
pub fn run_stdin_tool(program: &str, args: &[&str], stdin_data: &str) -> Result<(), String> {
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

    let output =
        child.wait_with_output().map_err(|e| format!("failed waiting for `{program}`: {e}"))?;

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
pub fn verus_env(repo_root: &Path) -> Vec<(&'static str, String)> {
    let mac = repo_root.join(".tools/verus-arm64-macos");
    let linux = repo_root.join(".tools/verus-x86-linux");
    let tool_dir = if mac.is_dir() {
        Some(mac)
    } else if linux.is_dir() {
        Some(linux)
    } else {
        None
    };

    let Some(dir) = tool_dir else {
        return Vec::new();
    };

    let mut envs = Vec::new();
    let current_path = env::var("PATH").unwrap_or_default();
    let new_path = if current_path.is_empty() {
        dir.display().to_string()
    } else {
        format!("{}:{current_path}", dir.display())
    };
    envs.push(("PATH", new_path));

    let z3 = env::var("VERUS_Z3_PATH")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| dir.join("z3").display().to_string());
    envs.push(("VERUS_Z3_PATH", z3));
    envs
}
