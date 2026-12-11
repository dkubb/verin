//! Deterministic generator and freshness checker for `llms-full.txt`.

use std::fmt::Write as _;
use std::fs;
use std::path::Path;

#[verin::domain(non_empty)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct NonEmptyText(String);

#[verin::domain(normal_relative_path)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct ExampleRelPath(String);

#[verin::domain(len(1..=64))]
#[derive(Debug, Clone)]
struct ExamplePaths(Vec<ExampleRelPath>);

fn read_non_empty(path: &Path, label: &str) -> Result<NonEmptyText, String> {
    let raw = fs::read_to_string(path).map_err(|e| format!("read {label}: {e}"))?;
    NonEmptyText::try_new(raw).map_err(|e| format!("{label} must not be empty: {e}"))
}

fn build_bundle(repo_root: &Path) -> Result<NonEmptyText, String> {
    let mut out = String::new();
    out.push_str("# verin — Complete LLM Reference\n\n");
    out.push_str(
        "Generated from `README.md`, `skills/verin/SKILL.md`, and `examples/*.rs` via `cargo xtask llms-full`.\n\n",
    );

    for doc in ["README.md", "skills/verin/SKILL.md"] {
        let content = read_non_empty(&repo_root.join(doc), doc)?;
        let _ = writeln!(out, "<!-- BEGIN {doc} -->");
        out.push_str(content.as_inner().trim_end());
        let _ = writeln!(out, "\n<!-- END {doc} -->\n");
    }

    let mut raw_paths: Vec<String> = fs::read_dir(repo_root.join("examples"))
        .map_err(|e| format!("read examples/: {e}"))?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|p| p.extension().is_some_and(|ext| ext == "rs"))
        .map(|p| p.strip_prefix(repo_root).unwrap_or(&p).to_string_lossy().replace('\\', "/"))
        .collect();
    raw_paths.sort();

    let mut validated_paths = Vec::with_capacity(raw_paths.len());
    for rel in raw_paths {
        let valid = ExampleRelPath::try_new(rel)
            .map_err(|e| format!("invalid example relative path: {e}"))?;
        validated_paths.push(valid);
    }

    let examples = ExamplePaths::try_new(validated_paths)
        .map_err(|e| format!("examples/ must contain 1..=64 .rs files: {e}"))?;

    out.push_str("## Runnable Examples\n\n");
    for rel in examples.as_inner() {
        let rel_str = rel.as_inner();
        let content = read_non_empty(&repo_root.join(rel_str), rel_str)?;
        let _ = writeln!(out, "### `{rel_str}`\n\n```rust");
        out.push_str(content.as_inner().trim_end());
        out.push_str("\n```\n\n");
    }

    NonEmptyText::try_new(out).map_err(|e| format!("generated llms-full.txt was empty: {e}"))
}

/// Generates `llms-full.txt`, or verifies it is up to date when `check_mode` is true.
pub fn run(repo_root: &Path, check_mode: bool) -> Result<(), String> {
    let expected = build_bundle(repo_root)?;
    let target = repo_root.join("llms-full.txt");

    if check_mode {
        let actual = fs::read_to_string(&target)
            .map_err(|e| format!("failed to read llms-full.txt: {e}"))?;
        if actual == *expected.as_inner() {
            println!("llms-full.txt is up to date ({} bytes)", actual.len());
            Ok(())
        } else {
            Err("llms-full.txt is stale; run `cargo xtask llms-full` to regenerate".to_owned())
        }
    } else {
        fs::write(&target, expected.as_inner())
            .map_err(|e| format!("failed to write llms-full.txt: {e}"))?;
        println!("wrote llms-full.txt ({} bytes)", expected.as_inner().len());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::build_bundle;

    #[test]
    fn builds_non_empty_bundle_covering_docs_and_examples() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let bundle = build_bundle(root).unwrap();
        let text = bundle.as_inner();
        assert!(text.contains("<!-- BEGIN README.md -->"));
        assert!(text.contains("<!-- BEGIN skills/verin/SKILL.md -->"));
        assert!(text.contains("### `examples/17_entity_uuid.rs`"));
    }
}
