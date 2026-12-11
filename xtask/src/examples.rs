//! Builds and runs every registered `[[example]]` in `Cargo.toml` under both
//! minimal `required-features` and `--all-features`.

use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::cmd::{Program, StdinMode, Tool, run_status};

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

#[verin::domain(len(1..=64), distinct_by(ExampleEntry::name))]
#[derive(Debug, Clone)]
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
pub fn run(repo_root: &Path) -> Result<(), String> {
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
                run_status(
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
                run_status(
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
        run_status(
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
    mod parse_examples {
        use std::fs;
        use std::path::Path;

        use super::super::parse_examples;

        #[test]
        fn parses_all_registered_workspace_examples() {
            let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
            let raw = fs::read_to_string(root.join("Cargo.toml")).unwrap();
            let examples = parse_examples(&raw).unwrap();
            assert_eq!(examples.as_inner().len(), 17);
            assert_eq!(examples.first().name.as_inner(), "01_discount_rate");
            assert!(examples.first().required_features.is_none());
            assert_eq!(examples.last().name.as_inner(), "17_entity_uuid");
            assert_eq!(
                examples.last().required_features.as_ref().unwrap().first().as_inner(),
                "uuid"
            );
        }

        #[test]
        fn rejects_invalid_duplicate_and_oversized_examples() {
            for bad in [
                "[[example]]\nname = \"\"\n",
                "[[example]]\nname = \"bad/name\"\n",
                "[[example]]\nname = \"ok\"\nrequired-features = [\"a,b\"]\n",
                "[[example]]\nname = \"ok\"\nrequired-features = []\n",
                "[[example]]\nname = \"ok\"\nrequired-features = [\"uuid\", \"uuid\"]\n",
                "[[example]]\nname = \"dup\"\n[[example]]\nname = \"dup\"\n",
            ] {
                assert!(parse_examples(bad).is_err(), "should reject:\n{bad}");
            }
            let too_long = format!("[[example]]\nname = \"{}\"\n", "a".repeat(129));
            assert!(parse_examples(&too_long).is_err());
        }
    }
}

#[cfg(test)]
mod proptests {
    mod parse_examples {
        use std::fmt::Write as _;

        use proptest::prelude::*;

        use super::super::parse_examples;

        proptest! {
            #![proptest_config(proptest::test_runner::Config {
                cases: 32,
                failure_persistence: None,
                ..proptest::test_runner::Config::default()
            })]

            #[test]
            fn parses_unique_valid_examples_and_rejects_duplicates(
                count in 1usize..=8usize,
                feat in "[a-z][a-z0-9_-]{0,12}",
            ) {
                let mut toml = String::new();
                for idx in 0..count {
                    let _ = writeln!(
                        toml,
                        "[[example]]\nname = \"ex_{idx}\"\nrequired-features = [\"{feat}\"]\n"
                    );
                }
                let parsed = parse_examples(&toml).unwrap();
                prop_assert_eq!(parsed.as_inner().len(), count);
                prop_assert_eq!(
                    parsed.first().required_features.as_ref().unwrap().first().as_inner(),
                    &feat
                );

                let dup = "[[example]]\nname = \"ex_0\"\n[[example]]\nname = \"ex_0\"\n";
                prop_assert!(parse_examples(dup).is_err());
            }
        }
    }
}
