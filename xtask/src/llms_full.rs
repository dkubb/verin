//! Deterministic generator and freshness checker for `llms-full.txt`.

use std::fmt::Write as _;
use std::fs;
use std::path::Path;

#[verin::domain(bytes(1..=131_072))]
#[derive(Debug, Clone, PartialEq, Eq)]
struct SourceDocText(String);

#[verin::domain(bytes(1..=1_048_576))]
#[derive(Debug, Clone, PartialEq, Eq)]
struct LlmsBundle(String);

#[verin::domain(
    normal_relative_path,
    bytes(1..=256),
    each_char(ascii_alphanumeric | '/' | '_' | '-' | '.')
)]
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct ExampleRelPath(String);

#[verin::domain(len(1..=64), distinct)]
#[derive(Debug, Clone)]
struct ExamplePaths(Vec<ExampleRelPath>);

// A directory entry is one path component; a literal backslash must never turn
// into a path separator when constructing the bundle label.
fn example_label(path: &Path) -> Result<ExampleRelPath, String> {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| format!("invalid example filename `{}`", path.display()))?;
    ExampleRelPath::try_new(format!("examples/{name}"))
        .map_err(|e| format!("invalid example relative path `{}`: {e}", path.display()))
}

#[verin::closed_set]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SourceDoc {
    #[verin(wire = "README.md")]
    Readme,
    #[verin(wire = "skills/verin/SKILL.md")]
    VerinSkill,
}

/// Execution mode for `cargo xtask llms-full`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LlmsFullMode {
    Write,
    Check,
}

fn io_err(err: impl core::fmt::Display) -> String {
    err.to_string()
}

fn read_source_doc(path: &Path, label: &str) -> Result<SourceDocText, String> {
    let raw = fs::read_to_string(path).map_err(|e| format!("read {label}: {e}"))?;
    SourceDocText::try_new(raw).map_err(|e| format!("{label} failed SourceDocText bounds: {e}"))
}

fn collect_rs_paths(dir: &Path) -> std::io::Result<Vec<std::path::PathBuf>> {
    collect_rs_entries(fs::read_dir(dir)?)
}

fn collect_rs_entries(
    entries: impl Iterator<Item = std::io::Result<fs::DirEntry>>,
) -> std::io::Result<Vec<std::path::PathBuf>> {
    let mut paths = Vec::new();
    for entry in entries {
        let path = entry?.path();
        if path.extension().is_some_and(|ext| ext == "rs") {
            paths.push(path);
        }
    }
    Ok(paths)
}

fn build_bundle(repo_root: &Path) -> Result<LlmsBundle, String> {
    let mut out = String::new();
    out.push_str("# verin — Complete LLM Reference\n\n");
    out.push_str(
        "Generated from `README.md`, `skills/verin/SKILL.md`, and `examples/*.rs` via `cargo xtask llms-full`.\n\n",
    );

    for doc in SourceDoc::members() {
        let doc_path = doc.as_str();
        let content = read_source_doc(&repo_root.join(doc_path), doc_path)?;
        let _ = writeln!(out, "<!-- BEGIN {doc_path} -->");
        out.push_str(content.as_inner().trim_end());
        let _ = writeln!(out, "\n<!-- END {doc_path} -->\n");
    }

    let mut validated_paths = Vec::new();
    for path in collect_rs_paths(&repo_root.join("examples")).map_err(io_err)? {
        validated_paths.push((example_label(&path)?, path));
    }
    validated_paths.sort();

    let (labels, paths): (Vec<_>, Vec<_>) = validated_paths.into_iter().unzip();
    let examples = ExamplePaths::try_new(labels)
        .map_err(|e| format!("examples/ must contain 1..=64 distinct .rs files: {e}"))?;

    out.push_str("## Runnable Examples\n\n");
    for (rel, path) in examples.as_inner().iter().zip(paths) {
        let rel_str = rel.as_inner();
        let content = read_source_doc(&path, rel_str)?;
        let _ = writeln!(out, "### `{rel_str}`\n\n```rust");
        out.push_str(content.as_inner().trim_end());
        out.push_str("\n```\n\n");
    }

    LlmsBundle::try_new(out).map_err(|e| format!("generated llms-full.txt out of bounds: {e}"))
}

/// Generates `llms-full.txt`, or verifies it is up to date when `mode` is [`LlmsFullMode::Check`].
pub fn run(repo_root: &Path, mode: LlmsFullMode) -> Result<(), String> {
    let expected = build_bundle(repo_root)?;
    let target = repo_root.join("llms-full.txt");

    match mode {
        LlmsFullMode::Check => {
            let actual = fs::read_to_string(&target)
                .map_err(|e| format!("failed to read llms-full.txt: {e}"))?;
            if actual == *expected.as_inner() {
                println!("llms-full.txt is up to date ({} bytes)", actual.len());
                Ok(())
            } else {
                Err("llms-full.txt is stale; run `cargo xtask llms-full` to regenerate".to_owned())
            }
        }
        LlmsFullMode::Write => {
            fs::write(&target, expected.as_inner())
                .map_err(|e| format!("failed to write llms-full.txt: {e}"))?;
            println!("wrote llms-full.txt ({} bytes)", expected.as_inner().len());
            Ok(())
        }
    }
}

#[cfg(test)]
fn check_entry_error(value: &str) {
    let dir = crate::cmd::test_support::create_valid_fixture_repo("entry");
    let examples = dir.path().join("examples");
    fs::write(examples.join(format!("{value}.txt")), "").unwrap();
    let entries = fs::read_dir(&examples).unwrap().chain(None);
    assert_eq!(collect_rs_entries(entries).unwrap(), [examples.join("demo.rs")]);
    for missing in [examples.join("absent"), examples.join("demo.rs")] {
        let err = fs::read_dir(&missing).unwrap_err();
        let expected = err.raw_os_error();
        let entries = fs::read_dir(&examples).unwrap().chain(Some(Err(err)));
        assert_eq!(collect_rs_entries(entries).unwrap_err().raw_os_error(), expected);
    }
}

#[cfg(test)]
mod tests {
    mod run {
        use std::fs;

        use super::super::{LlmsFullMode, run};
        use crate::cmd::{TempDirGuard, TempEntryName};

        fn make_fixture(tag: &str) -> TempDirGuard {
            let name =
                TempEntryName::try_new(format!("verin_llms_{tag}_{}", std::process::id())).unwrap();
            let dir = TempDirGuard::create_under(&std::env::temp_dir(), &name).unwrap();
            fs::create_dir_all(dir.path().join("skills/verin")).unwrap();
            fs::create_dir_all(dir.path().join("examples")).unwrap();
            fs::write(dir.path().join("README.md"), "# Readme\n").unwrap();
            fs::write(dir.path().join("skills/verin/SKILL.md"), "# Skill\n").unwrap();
            fs::write(dir.path().join("examples/02_b.rs"), "fn main() {}\n").unwrap();
            fs::write(dir.path().join("examples/01_a.rs"), "fn main() {}\n").unwrap();
            fs::write(dir.path().join("examples/notes.txt"), "ignored\n").unwrap();
            dir
        }

        #[test]
        fn entry_error() {
            crate::llms_full::check_entry_error("demo");
        }

        #[test]
        fn writes_checks_sorts_and_enforces_all_error_paths() {
            let dir = make_fixture("ok");

            // Missing llms-full.txt fails Check.
            assert!(run(dir.path(), LlmsFullMode::Check).unwrap_err().contains("failed to read"));

            // Write creates sorted bundle; Check then succeeds.
            run(dir.path(), LlmsFullMode::Write).unwrap();
            let written = fs::read_to_string(dir.path().join("llms-full.txt")).unwrap();
            let pos_a = written.find("### `examples/01_a.rs`").unwrap();
            let pos_b = written.find("### `examples/02_b.rs`").unwrap();
            assert!(pos_a < pos_b);
            assert!(written.contains("<!-- BEGIN README.md -->"));
            assert!(written.contains("<!-- BEGIN skills/verin/SKILL.md -->"));
            assert!(!written.contains("notes.txt"));
            run(dir.path(), LlmsFullMode::Check).unwrap();

            // Stale llms-full.txt fails Check.
            fs::write(dir.path().join("llms-full.txt"), "stale").unwrap();
            assert!(run(dir.path(), LlmsFullMode::Check).unwrap_err().contains("stale"));

            // Write fails when llms-full.txt is a directory.
            fs::remove_file(dir.path().join("llms-full.txt")).unwrap();
            fs::create_dir(dir.path().join("llms-full.txt")).unwrap();
            assert!(run(dir.path(), LlmsFullMode::Write).unwrap_err().contains("failed to write"));
            fs::remove_dir(dir.path().join("llms-full.txt")).unwrap();

            // Invalid example filename triggers ExampleRelPath error.
            fs::write(dir.path().join("examples/bad name.rs"), "fn main() {}\n").unwrap();
            assert!(
                run(dir.path(), LlmsFullMode::Write)
                    .unwrap_err()
                    .contains("invalid example relative path")
            );
            fs::remove_file(dir.path().join("examples/bad name.rs")).unwrap();

            // Empty example fails SourceDocText bounds.
            fs::write(dir.path().join("examples/01_a.rs"), "").unwrap();
            assert!(run(dir.path(), LlmsFullMode::Write).unwrap_err().contains("SourceDocText"));
            fs::write(dir.path().join("examples/01_a.rs"), "fn main() {}\n").unwrap();

            // Oversized aggregate bundle > 1 MiB fails LlmsBundle bounds.
            let chunk = "a".repeat(130_000);
            for i in 0..9 {
                fs::write(dir.path().join(format!("examples/big_{i}.rs")), &chunk).unwrap();
            }
            assert!(run(dir.path(), LlmsFullMode::Write).unwrap_err().contains("out of bounds"));

            // Empty examples/ fails ExamplePaths bounds.
            let empty_ex = make_fixture("empty_ex");
            fs::remove_file(empty_ex.path().join("examples/01_a.rs")).unwrap();
            fs::remove_file(empty_ex.path().join("examples/02_b.rs")).unwrap();
            assert!(run(empty_ex.path(), LlmsFullMode::Write).unwrap_err().contains("1..=64"));

            // Missing examples/ fails read_dir.
            fs::remove_dir_all(empty_ex.path().join("examples")).unwrap();
            assert!(run(empty_ex.path(), LlmsFullMode::Write).is_err());

            // Missing README.md fails read_source_doc.
            fs::remove_file(empty_ex.path().join("README.md")).unwrap();
            assert!(
                run(empty_ex.path(), LlmsFullMode::Write).unwrap_err().contains("read README.md")
            );
        }

        #[test]
        fn literal_backslash() {
            crate::llms_full::check_literal_backslash("a");
        }
    }
}

#[cfg(test)]
fn check_literal_backslash(value: &str) {
    use std::os::unix::ffi::OsStrExt as _;
    let repo = crate::cmd::test_support::create_valid_fixture_repo("literal");
    let root = repo.path();
    let nested = root.join(format!("examples/{value}/b.rs"));
    fs::create_dir(nested.parent().unwrap()).unwrap();
    fs::write(&nested, "// nested").unwrap();
    run(root, LlmsFullMode::Write).unwrap();
    let bundle = root.join("llms-full.txt");
    let original = fs::read_to_string(&bundle).unwrap();
    assert!(original.contains("examples/demo.rs"));
    assert!(!original.contains("// nested"));
    fs::write(&nested, "// changed nested").unwrap();
    run(root, LlmsFullMode::Check).unwrap();
    let top = root.join(format!(r"examples/{value}\b.rs"));
    let rejects_and_keeps_bundle = || {
        for mode in [LlmsFullMode::Write, LlmsFullMode::Check] {
            assert!(run(root, mode).unwrap_err().contains("invalid example"));
            assert_eq!(fs::read_to_string(&bundle).unwrap(), original);
        }
    };
    for body in ["// top", "// changed"] {
        fs::write(&top, body).unwrap();
        rejects_and_keeps_bundle();
    }
    fs::remove_file(nested).unwrap();
    rejects_and_keeps_bundle();
    fs::remove_file(top).unwrap();
    let invalid = Path::new(std::ffi::OsStr::from_bytes(b"bad\xff.rs"));
    assert!(example_label(invalid).unwrap_err().contains("invalid example filename"));
    let unicode = root.join("examples/café.rs");
    fs::write(&unicode, "// unsupported").unwrap();
    assert!(run(root, LlmsFullMode::Write).unwrap_err().contains("invalid example"));
    fs::remove_file(unicode).unwrap();
    run(root, LlmsFullMode::Check).unwrap();
}

#[cfg(test)]
mod proptests {
    mod run {
        use std::fs;

        use proptest::prelude::*;

        use super::super::{LlmsFullMode, run};
        use crate::cmd::{TempDirGuard, TempEntryName};

        #[test]
        fn entry_error() {
            use proptest::test_runner::{Config, TestRunner};
            let mut runner = TestRunner::new(Config {
                cases: 16,
                max_local_rejects: 0,
                max_global_rejects: 0,
                failure_persistence: None,
                ..Config::default()
            });
            runner
                .run(&("[a-z]{1,12}"), |value| {
                    crate::llms_full::check_entry_error(&value);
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
            fn roundtrips_write_check_and_rejects_all_boundary_violations(
                id in 0u32..100_000u32,
                body in proptest::string::string_regex("[a-zA-Z0-9][a-zA-Z0-9_-]{0,38}")
                    .expect("valid pattern"),
            ) {
                let name = TempEntryName::try_new(format!(
                    "verin_prop_llms_{}_{id}",
                    std::process::id()
                ))
                .unwrap();
                let dir = TempDirGuard::create_under(&std::env::temp_dir(), &name).unwrap();
                fs::create_dir_all(dir.path().join("skills/verin")).unwrap();
                fs::create_dir_all(dir.path().join("examples")).unwrap();
                fs::write(dir.path().join("README.md"), format!("# {body}\n")).unwrap();
                fs::write(dir.path().join("skills/verin/SKILL.md"), format!("## {body}\n")).unwrap();
                fs::write(dir.path().join("examples/02_b.rs"), format!("// {body}\n")).unwrap();
                fs::write(dir.path().join("examples/01_a.rs"), format!("// {body}\n")).unwrap();
                fs::write(dir.path().join("examples/skip.txt"), "skip").unwrap();

                prop_assert!(run(dir.path(), LlmsFullMode::Check).is_err());
                run(dir.path(), LlmsFullMode::Write).unwrap();
                let written = fs::read_to_string(dir.path().join("llms-full.txt")).unwrap();
                prop_assert!(written.contains(&body));
                prop_assert!(
                    written.find("### `examples/01_a.rs`").unwrap()
                        < written.find("### `examples/02_b.rs`").unwrap()
                );
                run(dir.path(), LlmsFullMode::Check).unwrap();

                fs::write(dir.path().join("llms-full.txt"), "stale").unwrap();
                prop_assert!(run(dir.path(), LlmsFullMode::Check).is_err());

                fs::remove_file(dir.path().join("llms-full.txt")).unwrap();
                fs::create_dir(dir.path().join("llms-full.txt")).unwrap();
                prop_assert!(run(dir.path(), LlmsFullMode::Write).is_err());
                fs::remove_dir(dir.path().join("llms-full.txt")).unwrap();

                fs::write(dir.path().join("examples/bad name.rs"), "fn main() {}\n").unwrap();
                prop_assert!(run(dir.path(), LlmsFullMode::Write).is_err());
                fs::remove_file(dir.path().join("examples/bad name.rs")).unwrap();

                fs::write(dir.path().join("examples/01_a.rs"), "").unwrap();
                prop_assert!(run(dir.path(), LlmsFullMode::Write).is_err());
                fs::write(dir.path().join("examples/01_a.rs"), "fn main() {}\n").unwrap();

                let chunk = "a".repeat(130_000);
                for i in 0..9 {
                    fs::write(dir.path().join(format!("examples/big_{i}.rs")), &chunk).unwrap();
                }
                prop_assert!(run(dir.path(), LlmsFullMode::Write).is_err());
                for i in 0..9 {
                    fs::remove_file(dir.path().join(format!("examples/big_{i}.rs"))).unwrap();
                }

                fs::remove_file(dir.path().join("examples/01_a.rs")).unwrap();
                fs::remove_file(dir.path().join("examples/02_b.rs")).unwrap();
                prop_assert!(run(dir.path(), LlmsFullMode::Write).is_err());

                fs::remove_dir_all(dir.path().join("examples")).unwrap();
                prop_assert!(run(dir.path(), LlmsFullMode::Write).is_err());

                fs::remove_file(dir.path().join("README.md")).unwrap();
                prop_assert!(run(dir.path(), LlmsFullMode::Write).is_err());
            }
        }

        #[test]
        fn literal_backslash() {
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
                    crate::llms_full::check_literal_backslash(&value);
                    Ok(())
                })
                .unwrap();
        }
    }
}
