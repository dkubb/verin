//! Builds and runs every registered `[[example]]` in `Cargo.toml` under both
//! minimal `required-features` and `--all-features`.

use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::cmd::{CommandRunner, Program, StdinMode, Tool};

#[verin::domain(bytes(1..=128), each_char(ascii_alphanumeric | '_' | '-'))]
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct ExampleName(String);

#[verin::domain(bytes(1..=64), each_char(ascii_alphanumeric | '_' | '-'))]
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct FeatureName(String);

#[verin::domain(len(1..=32), distinct)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct RequiredFeatures(Vec<FeatureName>);

#[derive(Debug, Clone, Deserialize, Serialize, verin::Value)]
struct ExampleEntry {
    name: ExampleName,
    #[serde(default, rename = "required-features")]
    required_features: Option<RequiredFeatures>,
}

impl ExampleEntry {
    fn name(&self) -> &ExampleName {
        &self.name
    }
}

#[verin::domain(len(1..=64), distinct_by(ExampleEntry::name, wire_key_preserving), no_proptest)]
#[derive(Debug)]
struct ExampleList(Vec<ExampleEntry>);

#[derive(Debug, Deserialize)]
struct CargoManifest {
    #[serde(rename = "example")]
    examples: ExampleList,
}

fn parse_examples(cargo_toml: &str) -> Result<ExampleList, String> {
    let manifest: CargoManifest = toml::from_str(cargo_toml)
        .map_err(|e| format!("failed to parse [[example]] entries from Cargo.toml: {e}"))?;
    Ok(manifest.examples)
}

/// Runs every registered example under minimal required features and `--all-features`.
pub fn run(repo_root: &Path, runner: &mut impl CommandRunner) -> Result<(), String> {
    let manifest_path = repo_root.join("Cargo.toml");
    let raw = fs::read_to_string(&manifest_path)
        .map_err(|e| format!("failed to read {}: {e}", manifest_path.display()))?;
    let examples = parse_examples(&raw)?;

    let cargo = Program::Tool(Tool::Cargo);
    for entry in examples.as_inner() {
        let name = entry.name.as_inner();
        match &entry.required_features {
            None => {
                println!("Running example (no-default-features): {name}");
                runner.run_status(
                    &cargo,
                    &["run", "--example", name, "--no-default-features", "--quiet"],
                    &[],
                    &[],
                    StdinMode::Inherit,
                    Some(repo_root),
                )?;
            }
            Some(features) => {
                let feats: String = features
                    .as_inner()
                    .iter()
                    .map(|f| f.as_inner().as_str())
                    .collect::<Vec<_>>()
                    .join(",");
                println!("Running example (minimal features {feats}): {name}");
                runner.run_status(
                    &cargo,
                    &[
                        "run",
                        "--example",
                        name,
                        "--features",
                        &feats,
                        "--no-default-features",
                        "--quiet",
                    ],
                    &[],
                    &[],
                    StdinMode::Inherit,
                    Some(repo_root),
                )?;
            }
        }

        println!("Running example (all-features): {name}");
        runner.run_status(
            &cargo,
            &["run", "--all-features", "--example", name, "--quiet"],
            &[],
            &[],
            StdinMode::Inherit,
            Some(repo_root),
        )?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    mod run {
        use std::fs;

        use super::super::run;
        use crate::cmd::test_support::FakeRunner;
        use crate::cmd::{StdinMode, TempDirGuard, TempEntryName};

        fn make_temp_repo(tag: &str) -> TempDirGuard {
            let name =
                TempEntryName::try_new(format!("verin_examples_{tag}_{}", std::process::id()))
                    .unwrap();
            TempDirGuard::create_under(&std::env::temp_dir(), &name).unwrap()
        }

        #[test]
        fn executes_minimal_and_all_features_for_each_example_and_propagates_errors() {
            let repo = make_temp_repo("ok");
            let mut runner = FakeRunner::default();
            assert!(run(repo.path(), &mut runner).unwrap_err().contains("failed to read"));

            fs::write(
                repo.path().join("Cargo.toml"),
                concat!(
                    "[[example]]\nname = \"01_basic\"\n",
                    "[[example]]\nname = \"02_uuid\"\nrequired-features = [\"uuid\", \"serde\"]\n",
                ),
            )
            .unwrap();
            run(repo.path(), &mut runner).unwrap();
            assert_eq!(runner.status_calls.len(), 4);
            assert_eq!(runner.status_calls[0].program, "cargo");
            assert_eq!(
                runner.status_calls[0].args,
                vec!["run", "--example", "01_basic", "--no-default-features", "--quiet"]
            );
            assert_eq!(runner.status_calls[0].stdin, StdinMode::Inherit);
            assert_eq!(runner.status_calls[0].cwd.as_deref(), Some(repo.path()));
            assert_eq!(
                runner.status_calls[1].args,
                vec!["run", "--all-features", "--example", "01_basic", "--quiet"]
            );
            assert_eq!(
                runner.status_calls[2].args,
                vec![
                    "run",
                    "--example",
                    "02_uuid",
                    "--features",
                    "uuid,serde",
                    "--no-default-features",
                    "--quiet",
                ]
            );
            assert_eq!(
                runner.status_calls[3].args,
                vec!["run", "--all-features", "--example", "02_uuid", "--quiet"]
            );

            // Propagates failures on no-default-features, minimal-features, and all-features steps.
            for fail_at in 0..4 {
                let mut failing = FakeRunner::default();
                for _ in 0..fail_at {
                    failing.push_status(Ok(()));
                }
                failing.push_status(Err("boom".to_owned()));
                assert_eq!(run(repo.path(), &mut failing).unwrap_err(), "boom");
            }
        }

        #[test]
        fn rejects_invalid_duplicate_and_oversized_examples() {
            let repo = make_temp_repo("bad");
            let mut runner = FakeRunner::default();
            let too_long = format!("[[example]]\nname = \"{}\"\n", "a".repeat(129));
            for bad in [
                "[[example]]\nname = \"\"\n",
                "[[example]]\nname = \"bad/name\"\n",
                "[[example]]\nname = \"ok\"\nrequired-features = [\"a,b\"]\n",
                "[[example]]\nname = \"ok\"\nrequired-features = []\n",
                "[[example]]\nname = \"ok\"\nrequired-features = [\"uuid\", \"uuid\"]\n",
                "[[example]]\nname = \"dup\"\n[[example]]\nname = \"dup\"\n",
                too_long.as_str(),
            ] {
                fs::write(repo.path().join("Cargo.toml"), bad).unwrap();
                assert!(run(repo.path(), &mut runner).is_err(), "should reject:\n{bad}");
            }
        }
    }
}

#[cfg(test)]
mod proptests {
    mod run {
        use std::fmt::Write as _;
        use std::fs;

        use proptest::prelude::*;

        use super::super::{FeatureName, run};
        use crate::cmd::test_support::FakeRunner;
        use crate::cmd::{TempDirGuard, TempEntryName};

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 16,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn runs_two_commands_per_example_and_enforces_manifest_invariants(
                id in 0u32..100_000u32,
                count in 1usize..=4usize,
                feat in any::<FeatureName>(),
            ) {
                let feat = feat.as_inner();
                let name = TempEntryName::try_new(format!(
                    "verin_prop_ex_{}_{id}",
                    std::process::id()
                ))
                .unwrap();
                let repo = TempDirGuard::create_under(&std::env::temp_dir(), &name).unwrap();
                let mut runner = FakeRunner::default();
                prop_assert!(run(repo.path(), &mut runner).is_err());

                let mut toml = String::from("[[example]]\nname = \"ex_plain\"\n");
                for idx in 0..count {
                    let _ = writeln!(
                        toml,
                        "[[example]]\nname = \"ex_{idx}\"\nrequired-features = [\"{feat}\"]\n"
                    );
                }
                fs::write(repo.path().join("Cargo.toml"), &toml).unwrap();
                run(repo.path(), &mut runner).unwrap();
                prop_assert_eq!(runner.status_calls.len(), (count + 1) * 2);
                prop_assert_eq!(
                    &runner.status_calls[0].args,
                    &vec!["run", "--example", "ex_plain", "--no-default-features", "--quiet"]
                );
                prop_assert_eq!(
                    &runner.status_calls[1].args,
                    &vec!["run", "--all-features", "--example", "ex_plain", "--quiet"]
                );
                prop_assert_eq!(
                    &runner.status_calls[2].args,
                    &vec![
                        "run",
                        "--example",
                        "ex_0",
                        "--features",
                        feat.as_str(),
                        "--no-default-features",
                        "--quiet",
                    ]
                );

                for fail_at in 0..3 {
                    let mut failing = FakeRunner::default();
                    for _ in 0..fail_at {
                        failing.push_status(Ok(()));
                    }
                    failing.push_status(Err("fail".to_owned()));
                    prop_assert_eq!(run(repo.path(), &mut failing).unwrap_err(), "fail");
                }

                fs::write(
                    repo.path().join("Cargo.toml"),
                    "[[example]]\nname = \"dup\"\n[[example]]\nname = \"dup\"\n",
                )
                .unwrap();
                prop_assert!(run(repo.path(), &mut runner).is_err());
            }
        }
    }
}
