//! Builds and runs every registered `[[example]]` in `Cargo.toml` under both
//! minimal `required-features` and `--all-features`.

use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::cmd::{Program, StdinMode, Tool, run_status};

#[verin::domain(non_empty)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct ExampleName(String);

#[verin::domain(non_empty)]
#[derive(Debug, Clone, PartialEq, Eq)]
struct FeatureName(String);

#[derive(Debug, Clone, Deserialize, Serialize, verin::Value)]
struct ExampleEntry {
    name: ExampleName,
    #[serde(default, rename = "required-features")]
    required_features: Vec<FeatureName>,
}

#[verin::domain(len(1..=64))]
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
        if entry.required_features.is_empty() {
            println!("Running example (no-default-features): {name}");
            run_status(
                &cargo,
                &["run", "--example", name, "--no-default-features", "--quiet"],
                &[],
                &[],
                StdinMode::Inherit,
                Some(repo_root),
            )?;
        } else {
            let feats: String = entry
                .required_features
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
    use std::fs;
    use std::path::Path;

    use super::parse_examples;

    #[test]
    fn parses_all_registered_workspace_examples() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let raw = fs::read_to_string(root.join("Cargo.toml")).unwrap();
        let examples = parse_examples(&raw).unwrap();
        assert_eq!(examples.as_inner().len(), 17);
        assert_eq!(examples.first().name.as_inner(), "01_discount_rate");
        assert_eq!(examples.first().required_features, []);
        assert_eq!(examples.last().name.as_inner(), "17_entity_uuid");
        assert_eq!(examples.last().required_features.first().unwrap().as_inner(), "uuid");
    }

    #[test]
    fn rejects_empty_example_name() {
        let bad = "[[example]]\nname = \"\"\n";
        assert!(parse_examples(bad).is_err());
    }
}
