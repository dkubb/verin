//! Deterministic generator and freshness checker for `llms-full.txt`.

use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use crate::cmd::parse_repo_rel_path;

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

fn read_source_doc(path: &Path, label: &str) -> Result<SourceDocText, String> {
    let raw = fs::read_to_string(path).map_err(|e| format!("read {label}: {e}"))?;
    SourceDocText::try_new(raw).map_err(|e| format!("{label} failed SourceDocText bounds: {e}"))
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
    let entries =
        fs::read_dir(repo_root.join("examples")).map_err(|e| format!("read examples/: {e}"))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("read examples/ entry: {e}"))?;
        let path = entry.path();
        if path.extension().is_some_and(|ext| ext == "rs") {
            let rel = parse_repo_rel_path(repo_root, &path)?;
            let valid = ExampleRelPath::try_new(rel.into_inner())
                .map_err(|e| format!("invalid example relative path `{}`: {e}", path.display()))?;
            validated_paths.push(valid);
        }
    }
    validated_paths.sort();

    let examples = ExamplePaths::try_new(validated_paths)
        .map_err(|e| format!("examples/ must contain 1..=64 distinct .rs files: {e}"))?;

    out.push_str("## Runnable Examples\n\n");
    for rel in examples.as_inner() {
        let rel_str = rel.as_inner();
        let content = read_source_doc(&repo_root.join(rel_str), rel_str)?;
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
mod tests {
    mod build_bundle {
        use std::path::Path;

        use super::super::build_bundle;

        #[test]
        fn builds_bounded_bundle_covering_docs_and_examples() {
            let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
            let bundle = build_bundle(root).unwrap();
            let text = bundle.as_inner();
            assert!(text.contains("<!-- BEGIN README.md -->"));
            assert!(text.contains("<!-- BEGIN skills/verin/SKILL.md -->"));
            assert!(text.contains("### `examples/17_entity_uuid.rs`"));
        }
    }

    mod source_doc_text {
        mod try_new {
            use super::super::super::SourceDocText;

            #[test]
            fn rejects_empty_and_accepts_bounded_docs() {
                assert!(SourceDocText::try_new(String::new()).is_err());
                assert!(SourceDocText::try_new("# Title\n".to_owned()).is_ok());
            }
        }
    }

    mod llms_bundle {
        mod try_new {
            use super::super::super::LlmsBundle;

            #[test]
            fn rejects_empty_and_accepts_bounded_bundle() {
                assert!(LlmsBundle::try_new(String::new()).is_err());
                assert!(LlmsBundle::try_new("bundle".to_owned()).is_ok());
            }
        }
    }

    mod example_rel_path {
        mod try_new {
            use super::super::super::ExampleRelPath;

            #[test]
            fn rejects_traversal_and_accepts_normal_paths() {
                assert!(ExampleRelPath::try_new("../escape.rs".to_owned()).is_err());
                assert!(ExampleRelPath::try_new("examples/01.rs".to_owned()).is_ok());
            }
        }
    }

    mod example_paths {
        mod try_new {
            use super::super::super::{ExamplePaths, ExampleRelPath};

            #[test]
            fn rejects_duplicates_and_accepts_distinct_paths() {
                let p = ExampleRelPath::try_new("examples/01.rs".to_owned()).unwrap();
                let q = ExampleRelPath::try_new("examples/02.rs".to_owned()).unwrap();
                assert!(ExamplePaths::try_new(vec![p.clone(), p.clone()]).is_err());
                assert!(ExamplePaths::try_new(vec![p, q]).is_ok());
            }
        }
    }
}

#[cfg(test)]
mod proptests {
    mod build_bundle {
        use std::path::Path;

        use proptest::prelude::*;

        use super::super::build_bundle;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 8,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn bundle_is_deterministic_across_runs(_seed in 0u8..8u8) {
                let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
                let a = build_bundle(root).unwrap();
                let b = build_bundle(root).unwrap();
                prop_assert_eq!(a, b);
            }
        }
    }

    mod source_doc_text {
        mod try_new {
            use proptest::prelude::*;

            use super::super::super::SourceDocText;

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn accepts_non_empty_bounded_text(s in "[a-zA-Z0-9 \n#_-]{1,128}") {
                    let doc = SourceDocText::try_new(s.clone()).unwrap();
                    prop_assert_eq!(doc.as_inner(), &s);
                }
            }
        }
    }

    mod llms_bundle {
        mod try_new {
            use proptest::prelude::*;

            use super::super::super::LlmsBundle;

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn accepts_non_empty_bounded_bundle(s in "[a-zA-Z0-9 \n#_-]{1,128}") {
                    let bundle = LlmsBundle::try_new(s.clone()).unwrap();
                    prop_assert_eq!(bundle.as_inner(), &s);
                }
            }
        }
    }

    mod example_rel_path {
        mod try_new {
            use proptest::prelude::*;

            use super::super::super::ExampleRelPath;

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn accepts_normal_example_paths_and_rejects_parent_traversal(
                    stem in "[a-z0-9_]{1,20}",
                ) {
                    let good = format!("examples/{stem}.rs");
                    prop_assert!(ExampleRelPath::try_new(good).is_ok());
                    let bad = format!("../{stem}.rs");
                    prop_assert!(ExampleRelPath::try_new(bad).is_err());
                }
            }
        }
    }

    mod example_paths {
        mod try_new {
            use proptest::prelude::*;

            use super::super::super::{ExamplePaths, ExampleRelPath};

            proptest! {
                #![proptest_config(proptest::test_runner::Config {
                    cases: 32,
                    failure_persistence: None,
                    ..proptest::test_runner::Config::default()
                })]

                #[test]
                fn accepts_distinct_paths_and_rejects_repeated_entries(count in 1usize..=8usize) {
                    let paths: Vec<ExampleRelPath> = (0..count)
                        .map(|i| ExampleRelPath::try_new(format!("examples/{i:02}.rs")).unwrap())
                        .collect();
                    prop_assert!(ExamplePaths::try_new(paths.clone()).is_ok());
                    let first = paths[0].clone();
                    prop_assert!(ExamplePaths::try_new(vec![first.clone(), first]).is_err());
                }
            }
        }
    }
}
