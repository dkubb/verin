//! Downstream feature-transition and capability-use matrix verifier (`AR-1` / `AR-1b`).
//!
//! Validates `tests/feature_matrix/inventory.toml` against
//! `tests/feature_matrix/Cargo.toml` and runs `cargo check` for every declared
//! `(bin, features)` cell, enforcing:
//! - exact 1:1 bijection between manifest `[[bin]]` targets and inventory bins,
//! - non-manual feature-additivity transitions (`from -> to` cannot reclassify a
//!   superset regression as `expected_diagnostic`),
//! - mandatory capability-use cells (`serde`, `schemars`, `proptest`) for every
//!   accepted declaration under feature sets enabling those capabilities, and
//! - exact pass/fail and diagnostic substring matching on every cell.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::str::FromStr;

use crate::cmd::{CommandRunner, Program, Tool};

const MATRIX_DIR: &str = "tests/feature_matrix";
const MATRIX_MANIFEST: &str = "tests/feature_matrix/Cargo.toml";
const MATRIX_INVENTORY: &str = "tests/feature_matrix/inventory.toml";

/// Valid Cargo features supported by `tests/feature_matrix/Cargo.toml`.
#[verin::closed_set]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum MatrixFeature {
    #[verin(wire = "chrono")]
    Chrono,
    #[verin(wire = "chrono-serde")]
    ChronoSerde,
    #[verin(wire = "decimal")]
    Decimal,
    #[verin(wire = "decimal-serde")]
    DecimalSerde,
    #[verin(wire = "proptest")]
    Proptest,
    #[verin(wire = "schemars")]
    Schemars,
    #[verin(wire = "serde")]
    Serde,
    #[verin(wire = "url")]
    Url,
    #[verin(wire = "url-serde")]
    UrlSerde,
    #[verin(wire = "uuid")]
    Uuid,
    #[verin(wire = "uuid-serde")]
    UuidSerde,
}

/// Capabilities promised by feature sets and checked by dedicated capability-use bins.
#[verin::closed_set]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Capability {
    #[verin(wire = "serde")]
    Serde,
    #[verin(wire = "schemars")]
    Schemars,
    #[verin(wire = "proptest")]
    Proptest,
}

impl Capability {
    fn enabled_by(self, features: &BTreeSet<MatrixFeature>) -> bool {
        match self {
            Self::Serde => features.iter().any(|f| {
                matches!(
                    f,
                    MatrixFeature::Serde
                        | MatrixFeature::ChronoSerde
                        | MatrixFeature::DecimalSerde
                        | MatrixFeature::UrlSerde
                        | MatrixFeature::UuidSerde
                )
            }),
            Self::Schemars => features.contains(&MatrixFeature::Schemars),
            Self::Proptest => features.contains(&MatrixFeature::Proptest),
        }
    }
}

/// Role of a `[[bin]]` entry in the downstream feature matrix.
#[verin::closed_set]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BinRole {
    #[verin(wire = "declaration")]
    Declaration,
    #[verin(wire = "capability_use")]
    CapabilityUse,
}

/// Expected outcome of a `(bin, features)` cell.
#[verin::closed_set]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CellExpect {
    #[verin(wire = "ok")]
    Ok,
    #[verin(wire = "expected_diagnostic")]
    ExpectedDiagnostic,
    #[verin(wire = "known_failure")]
    KnownFailure,
}

/// Validated `[[bin]]` target name (`1..=128` ASCII identifier characters).
#[verin::domain(bytes(1..=128), each_char(ascii_alphanumeric | '_' | '-'))]
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct BinName(String);

/// Non-empty task owner identifier for `known_failure` cells (e.g., `NH-445`).
#[verin::domain(bytes(1..=64), each_char(ascii_alphanumeric | '_' | '-'))]
#[derive(Debug, Clone, PartialEq, Eq)]
struct TaskOwner(String);

/// Non-empty diagnostic substring pinned by failing cells.
#[verin::domain(bytes(1..=512))]
#[derive(Debug, Clone, PartialEq, Eq)]
struct DiagnosticNeedle(String);

type FeatureSet = BTreeSet<MatrixFeature>;
type BinMap = BTreeMap<BinName, ValidatedRole>;
type CapPairMap = BTreeMap<(BinName, Capability), BinName>;
type CellMap = BTreeMap<(BinName, FeatureSet), ValidatedExpect>;

#[derive(Debug, Clone, PartialEq, Eq)]
enum ValidatedRole {
    Declaration { manual_refusal: bool, opt_out_capabilities: BTreeSet<Capability> },
    CapabilityUse { declaration_bin: BinName, capability: Capability },
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ValidatedExpect {
    Ok,
    ExpectedDiagnostic(DiagnosticNeedle),
    KnownFailure { owner: TaskOwner, diagnostic: DiagnosticNeedle },
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ValidatedCell {
    bin: BinName,
    features: FeatureSet,
    expect: ValidatedExpect,
}

/// Fully validated downstream feature-matrix inventory.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ValidatedInventory {
    cells: Vec<ValidatedCell>,
}

fn format_features(features: &FeatureSet) -> String {
    features.iter().map(|f| f.as_str()).collect::<Vec<_>>().join(",")
}

/// Expands Cargo feature implications (`*-serde` enables both carrier and `serde`)
/// so superset comparisons recognize implied feature sets.
fn effective_features(features: &FeatureSet) -> FeatureSet {
    let mut expanded = features.clone();
    for &feat in features {
        match feat {
            MatrixFeature::ChronoSerde => {
                expanded.insert(MatrixFeature::Chrono);
                expanded.insert(MatrixFeature::Serde);
            }
            MatrixFeature::DecimalSerde => {
                expanded.insert(MatrixFeature::Decimal);
                expanded.insert(MatrixFeature::Serde);
            }
            MatrixFeature::UrlSerde => {
                expanded.insert(MatrixFeature::Url);
                expanded.insert(MatrixFeature::Serde);
            }
            MatrixFeature::UuidSerde => {
                expanded.insert(MatrixFeature::Uuid);
                expanded.insert(MatrixFeature::Serde);
            }
            _ => {}
        }
    }
    expanded
}

fn parse_string_field<'a>(table: &'a toml::Table, key: &str, ctx: &str) -> Result<&'a str, String> {
    table
        .get(key)
        .and_then(toml::Value::as_str)
        .ok_or_else(|| format!("{ctx}: missing or non-string field `{key}`"))
}

fn parse_optional_string_field<'a>(
    table: &'a toml::Table,
    key: &str,
    ctx: &str,
) -> Result<Option<&'a str>, String> {
    match table.get(key) {
        None => Ok(None),
        Some(value) => {
            value.as_str().map(Some).ok_or_else(|| format!("{ctx}: field `{key}` must be a string"))
        }
    }
}

fn parse_optional_bool_field(table: &toml::Table, key: &str, ctx: &str) -> Result<bool, String> {
    match table.get(key) {
        None => Ok(false),
        Some(value) => {
            value.as_bool().ok_or_else(|| format!("{ctx}: field `{key}` must be a boolean"))
        }
    }
}

fn parse_string_array<'a>(
    table: &'a toml::Table,
    key: &str,
    required: bool,
    ctx: &str,
) -> Result<Vec<&'a str>, String> {
    let Some(value) = table.get(key) else {
        if required {
            return Err(format!("{ctx}: missing array field `{key}`"));
        }
        return Ok(Vec::new());
    };
    let arr = value.as_array().ok_or_else(|| format!("{ctx}: field `{key}` must be an array"))?;
    let mut out = Vec::with_capacity(arr.len());
    for elem in arr {
        let s = elem
            .as_str()
            .ok_or_else(|| format!("{ctx}: every element of `{key}` must be a string"))?;
        out.push(s);
    }
    Ok(out)
}

fn parse_feature_set(raw: &[&str], ctx: &str) -> Result<FeatureSet, String> {
    let mut set = BTreeSet::new();
    for &item in raw {
        let feat = MatrixFeature::from_str(item)
            .map_err(|_| format!("{ctx}: unknown feature `{item}`"))?;
        if !set.insert(feat) {
            return Err(format!("{ctx}: duplicate feature `{item}`"));
        }
    }
    Ok(set)
}

fn parse_bin_name(raw: &str, ctx: &str) -> Result<BinName, String> {
    BinName::try_new(raw.to_owned()).map_err(|e| format!("{ctx}: invalid bin name `{raw}`: {e}"))
}

fn parse_table_array<'a>(
    root: &'a toml::Table,
    key: &str,
    ctx: &str,
) -> Result<Vec<&'a toml::Table>, String> {
    let arr = root
        .get(key)
        .and_then(toml::Value::as_array)
        .ok_or_else(|| format!("{ctx}: missing or non-array `[[{key}]]` section"))?;
    let mut out = Vec::with_capacity(arr.len());
    for (idx, value) in arr.iter().enumerate() {
        let table = value
            .as_table()
            .ok_or_else(|| format!("{ctx}: `{key}[{idx}]` must be a TOML table"))?;
        out.push(table);
    }
    Ok(out)
}

/// Parses all `[[bin]]` names from `tests/feature_matrix/Cargo.toml`.
fn parse_manifest_bins(cargo_toml: &str) -> Result<BTreeSet<BinName>, String> {
    let root: toml::Table = toml::from_str(cargo_toml)
        .map_err(|e| format!("failed to parse {MATRIX_MANIFEST}: {e}"))?;
    let bins = parse_table_array(&root, "bin", MATRIX_MANIFEST)?;
    let mut names = BTreeSet::new();
    for (idx, table) in bins.iter().enumerate() {
        let ctx = format!("{MATRIX_MANIFEST} bin[{idx}]");
        let name = parse_bin_name(parse_string_field(table, "name", &ctx)?, &ctx)?;
        if !names.insert(name.clone()) {
            return Err(format!("{ctx}: duplicate [[bin]] name `{}`", name.as_inner()));
        }
    }
    Ok(names)
}

fn parse_bin_entries(tables: &[&toml::Table]) -> Result<(BinMap, CapPairMap), String> {
    let mut bins: BTreeMap<BinName, ValidatedRole> = BTreeMap::new();
    let mut cap_pairs: BTreeMap<(BinName, Capability), BinName> = BTreeMap::new();
    let mut use_refs: Vec<(BinName, BinName, Capability)> = Vec::new();

    for (idx, table) in tables.iter().enumerate() {
        let ctx = format!("{MATRIX_INVENTORY} bins[{idx}]");
        let bin = parse_bin_name(parse_string_field(table, "bin", &ctx)?, &ctx)?;
        let role_raw = parse_string_field(table, "role", &ctx)?;
        let role =
            BinRole::from_str(role_raw).map_err(|_| format!("{ctx}: unknown role `{role_raw}`"))?;
        let manual_refusal = parse_optional_bool_field(table, "manual_refusal", &ctx)?;
        let decl_ref = parse_optional_string_field(table, "declaration_bin", &ctx)?;
        let cap_raw = parse_optional_string_field(table, "capability", &ctx)?;
        let opt_out_caps_raw = parse_string_array(table, "opt_out_capabilities", false, &ctx)?;

        let validated_role = match role {
            BinRole::Declaration => {
                if decl_ref.is_some() || cap_raw.is_some() {
                    return Err(format!(
                        "{ctx}: declaration bin `{}` must not set `declaration_bin` or `capability`",
                        bin.as_inner()
                    ));
                }
                let mut opt_out_capabilities = BTreeSet::new();
                for cap_str in opt_out_caps_raw {
                    let cap = Capability::from_str(cap_str)
                        .map_err(|_| format!("{ctx}: unknown capability `{cap_str}`"))?;
                    if !opt_out_capabilities.insert(cap) {
                        return Err(format!("{ctx}: duplicate opt-out capability `{cap_str}`"));
                    }
                }
                ValidatedRole::Declaration { manual_refusal, opt_out_capabilities }
            }
            BinRole::CapabilityUse => {
                if manual_refusal || !opt_out_caps_raw.is_empty() {
                    return Err(format!(
                        "{ctx}: capability_use bin `{}` must not set `manual_refusal` or `opt_out_capabilities`",
                        bin.as_inner()
                    ));
                }
                let decl_name = parse_bin_name(
                    decl_ref.ok_or_else(|| {
                        format!("{ctx}: capability_use requires `declaration_bin`")
                    })?,
                    &ctx,
                )?;
                let cap_str = cap_raw
                    .ok_or_else(|| format!("{ctx}: capability_use requires `capability`"))?;
                let capability = Capability::from_str(cap_str)
                    .map_err(|_| format!("{ctx}: unknown capability `{cap_str}`"))?;
                use_refs.push((bin.clone(), decl_name.clone(), capability));
                ValidatedRole::CapabilityUse { declaration_bin: decl_name, capability }
            }
        };

        if bins.insert(bin.clone(), validated_role).is_some() {
            return Err(format!("{ctx}: duplicate inventory bin `{}`", bin.as_inner()));
        }
    }

    for (use_bin, decl_bin, cap) in use_refs {
        match bins.get(&decl_bin) {
            Some(ValidatedRole::Declaration { .. }) => {}
            _ => {
                return Err(format!(
                    "{MATRIX_INVENTORY}: capability_use bin `{}` references non-declaration bin `{}`",
                    use_bin.as_inner(),
                    decl_bin.as_inner()
                ));
            }
        }
        if cap_pairs.insert((decl_bin.clone(), cap), use_bin.clone()).is_some() {
            return Err(format!(
                "{MATRIX_INVENTORY}: duplicate `{}` capability_use bin for `{}`",
                cap.as_str(),
                decl_bin.as_inner()
            ));
        }
    }

    Ok((bins, cap_pairs))
}

fn parse_cell_entries(
    tables: &[&toml::Table],
    bins: &BinMap,
) -> Result<(Vec<ValidatedCell>, CellMap), String> {
    let mut cells = Vec::with_capacity(tables.len());
    let mut cell_map: BTreeMap<(BinName, FeatureSet), ValidatedExpect> = BTreeMap::new();

    for (idx, table) in tables.iter().enumerate() {
        let ctx = format!("{MATRIX_INVENTORY} cells[{idx}]");
        let bin = parse_bin_name(parse_string_field(table, "bin", &ctx)?, &ctx)?;
        if !bins.contains_key(&bin) {
            return Err(format!("{ctx}: cell references unknown bin `{}`", bin.as_inner()));
        }
        let features_raw = parse_string_array(table, "features", true, &ctx)?;
        let features = parse_feature_set(&features_raw, &ctx)?;
        let expect_raw = parse_string_field(table, "expect", &ctx)?;
        let expect_kind = CellExpect::from_str(expect_raw)
            .map_err(|_| format!("{ctx}: unknown expect `{expect_raw}`"))?;
        let owner_raw = parse_optional_string_field(table, "owner", &ctx)?;
        let diag_raw = parse_optional_string_field(table, "diagnostic", &ctx)?;

        let expect = match expect_kind {
            CellExpect::Ok => {
                if owner_raw.is_some() || diag_raw.is_some() {
                    return Err(format!("{ctx}: `ok` cell must not set `owner` or `diagnostic`"));
                }
                ValidatedExpect::Ok
            }
            CellExpect::ExpectedDiagnostic => {
                if owner_raw.is_some() {
                    return Err(format!("{ctx}: `expected_diagnostic` cell must not set `owner`"));
                }
                let diag = diag_raw.ok_or_else(|| {
                    format!("{ctx}: `expected_diagnostic` cell requires `diagnostic`")
                })?;
                let needle = DiagnosticNeedle::try_new(diag.to_owned())
                    .map_err(|e| format!("{ctx}: invalid diagnostic needle: {e}"))?;
                ValidatedExpect::ExpectedDiagnostic(needle)
            }
            CellExpect::KnownFailure => {
                let owner_str = owner_raw
                    .ok_or_else(|| format!("{ctx}: `known_failure` cell requires `owner`"))?;
                let owner = TaskOwner::try_new(owner_str.to_owned())
                    .map_err(|e| format!("{ctx}: invalid owner `{owner_str}`: {e}"))?;
                let diag = diag_raw
                    .ok_or_else(|| format!("{ctx}: `known_failure` cell requires `diagnostic`"))?;
                let needle = DiagnosticNeedle::try_new(diag.to_owned())
                    .map_err(|e| format!("{ctx}: invalid diagnostic needle: {e}"))?;
                ValidatedExpect::KnownFailure { owner, diagnostic: needle }
            }
        };

        if cell_map.insert((bin.clone(), features.clone()), expect.clone()).is_some() {
            return Err(format!(
                "{ctx}: duplicate cell for `{}` under [{}]",
                bin.as_inner(),
                format_features(&features)
            ));
        }
        cells.push(ValidatedCell { bin, features, expect });
    }

    Ok((cells, cell_map))
}

fn validate_transitions(
    tables: &[&toml::Table],
    bins: &BinMap,
    cells: &[ValidatedCell],
    cell_map: &CellMap,
) -> Result<(), String> {
    let mut seen: BTreeSet<(BinName, FeatureSet, FeatureSet)> = BTreeSet::new();
    let mut transitioned_bins: BTreeSet<BinName> = BTreeSet::new();
    for (idx, table) in tables.iter().enumerate() {
        let ctx = format!("{MATRIX_INVENTORY} transitions[{idx}]");
        let bin = parse_bin_name(parse_string_field(table, "bin", &ctx)?, &ctx)?;
        match bins.get(&bin) {
            Some(ValidatedRole::Declaration { .. }) => {}
            _ => {
                return Err(format!(
                    "{ctx}: transition target `{}` must be a declaration bin",
                    bin.as_inner()
                ));
            }
        }
        let from = parse_feature_set(&parse_string_array(table, "from", true, &ctx)?, &ctx)?;
        let to = parse_feature_set(&parse_string_array(table, "to", true, &ctx)?, &ctx)?;
        let eff_from = effective_features(&from);
        let eff_to = effective_features(&to);
        if eff_from.len() >= eff_to.len() || !eff_from.is_subset(&eff_to) {
            return Err(format!(
                "{ctx}: transition `[{}] -> [{}]` must move to a strict superset",
                format_features(&from),
                format_features(&to)
            ));
        }
        if !seen.insert((bin.clone(), from.clone(), to.clone())) {
            return Err(format!(
                "{ctx}: duplicate transition for `{}`: `[{}] -> [{}]`",
                bin.as_inner(),
                format_features(&from),
                format_features(&to)
            ));
        }
        if !cell_map.contains_key(&(bin.clone(), from.clone())) {
            return Err(format!(
                "{ctx}: missing transition baseline cell `{}` under [{}]",
                bin.as_inner(),
                format_features(&from)
            ));
        }
        if !cell_map.contains_key(&(bin.clone(), to.clone())) {
            return Err(format!(
                "{ctx}: missing transition target cell `{}` under [{}]",
                bin.as_inner(),
                format_features(&to)
            ));
        }
        transitioned_bins.insert(bin);
    }

    for (bin, role) in bins {
        if matches!(role, ValidatedRole::Declaration { .. }) {
            let cell_count = cells.iter().filter(|c| &c.bin == bin).count();
            if cell_count > 1 && !transitioned_bins.contains(bin) {
                return Err(format!(
                    "{MATRIX_INVENTORY}: declaration bin `{}` has {cell_count} cells but no `[[transitions]]` row",
                    bin.as_inner()
                ));
            }
        }
    }
    Ok(())
}

fn validate_additivity_and_capabilities(
    bins: &BinMap,
    cap_pairs: &CapPairMap,
    cells: &[ValidatedCell],
    cell_map: &CellMap,
) -> Result<(), String> {
    // Enforce additivity: a non-manual declaration compiling in a smaller feature
    // set must compile in any superset unless classified as known_failure with owner.
    for (bin, role) in bins {
        if let ValidatedRole::Declaration { manual_refusal: false, .. } = role {
            let bin_cells: Vec<(&FeatureSet, FeatureSet, &ValidatedExpect)> = cells
                .iter()
                .filter(|c| &c.bin == bin)
                .map(|c| (&c.features, effective_features(&c.features), &c.expect))
                .collect();
            for (small_feats, small_eff, small_expect) in &bin_cells {
                if !matches!(small_expect, ValidatedExpect::Ok) {
                    continue;
                }
                for (big_feats, big_eff, big_expect) in &bin_cells {
                    if small_eff.len() < big_eff.len()
                        && small_eff.is_subset(big_eff)
                        && matches!(big_expect, ValidatedExpect::ExpectedDiagnostic(_))
                    {
                        return Err(format!(
                            "{MATRIX_INVENTORY}: non-manual declaration `{}` compiles under [{}] \
                             and cannot classify superset [{}] as expected_diagnostic; use \
                             known_failure with an owner",
                            bin.as_inner(),
                            format_features(small_feats),
                            format_features(big_feats)
                        ));
                    }
                }
            }
        }
    }

    // Fail-closed capability-use enforcement: every enabled capability on a
    // non-manual accepted declaration must have a paired capability_use cell
    // (not classified as expected_diagnostic) unless explicitly opted out.
    for cell in cells {
        match &bins[&cell.bin] {
            ValidatedRole::Declaration { manual_refusal: false, opt_out_capabilities }
                if matches!(cell.expect, ValidatedExpect::Ok) =>
            {
                for &cap in Capability::members() {
                    if opt_out_capabilities.contains(&cap) || !cap.enabled_by(&cell.features) {
                        continue;
                    }
                    let Some(use_bin) = cap_pairs.get(&(cell.bin.clone(), cap)) else {
                        return Err(format!(
                            "{MATRIX_INVENTORY}: declaration `{}` requires `{}` capability_use \
                             bin for [{}]",
                            cell.bin.as_inner(),
                            cap.as_str(),
                            format_features(&cell.features)
                        ));
                    };
                    let Some(use_expect) = cell_map.get(&(use_bin.clone(), cell.features.clone()))
                    else {
                        return Err(format!(
                            "{MATRIX_INVENTORY}: missing `{}` capability_use cell `{}` under [{}]",
                            cap.as_str(),
                            use_bin.as_inner(),
                            format_features(&cell.features)
                        ));
                    };
                    if matches!(use_expect, ValidatedExpect::ExpectedDiagnostic(_)) {
                        return Err(format!(
                            "{MATRIX_INVENTORY}: capability_use cell `{}` for accepted \
                             declaration `{}` under [{}] cannot be expected_diagnostic; use \
                             known_failure with an owner",
                            use_bin.as_inner(),
                            cell.bin.as_inner(),
                            format_features(&cell.features)
                        ));
                    }
                }
            }
            ValidatedRole::CapabilityUse { declaration_bin, capability } => {
                if !capability.enabled_by(&cell.features) {
                    return Err(format!(
                        "{MATRIX_INVENTORY}: capability_use cell `{}` under [{}] does not enable `{}`",
                        cell.bin.as_inner(),
                        format_features(&cell.features),
                        capability.as_str()
                    ));
                }
                if !cell_map.contains_key(&(declaration_bin.clone(), cell.features.clone())) {
                    return Err(format!(
                        "{MATRIX_INVENTORY}: capability_use cell `{}` under [{}] is missing \
                         declaration cell `{}`",
                        cell.bin.as_inner(),
                        format_features(&cell.features),
                        declaration_bin.as_inner()
                    ));
                }
            }
            ValidatedRole::Declaration { .. } => {}
        }
    }
    Ok(())
}

/// Validates the inventory against manifest `[[bin]]` targets and all additivity
/// and capability-use invariants.
fn validate_inventory(
    manifest_bins: &BTreeSet<BinName>,
    inventory_toml: &str,
) -> Result<ValidatedInventory, String> {
    let root: toml::Table = toml::from_str(inventory_toml)
        .map_err(|e| format!("failed to parse {MATRIX_INVENTORY}: {e}"))?;
    let bin_tables = parse_table_array(&root, "bins", MATRIX_INVENTORY)?;
    let transition_tables = parse_table_array(&root, "transitions", MATRIX_INVENTORY)?;
    let cell_tables = parse_table_array(&root, "cells", MATRIX_INVENTORY)?;

    let (bins, cap_pairs) = parse_bin_entries(&bin_tables)?;

    // Exact 1:1 bijection between Cargo.toml [[bin]] and inventory [[bins]].
    for bin in bins.keys() {
        if !manifest_bins.contains(bin) {
            return Err(format!(
                "{MATRIX_INVENTORY}: inventory bin `{}` has no [[bin]] entry in {MATRIX_MANIFEST}",
                bin.as_inner()
            ));
        }
    }
    for bin in manifest_bins {
        if !bins.contains_key(bin) {
            return Err(format!(
                "{MATRIX_MANIFEST}: [[bin]] `{}` has no row in {MATRIX_INVENTORY}",
                bin.as_inner()
            ));
        }
    }

    let (cells, cell_map) = parse_cell_entries(&cell_tables, &bins)?;

    let bins_with_cells: BTreeSet<&BinName> = cells.iter().map(|c| &c.bin).collect();
    for bin in bins.keys() {
        if !bins_with_cells.contains(bin) {
            return Err(format!(
                "{MATRIX_INVENTORY}: bin `{}` has no cells in `[[cells]]`",
                bin.as_inner()
            ));
        }
    }

    validate_transitions(&transition_tables, &bins, &cells, &cell_map)?;
    validate_additivity_and_capabilities(&bins, &cap_pairs, &cells, &cell_map)?;

    Ok(ValidatedInventory { cells })
}

fn build_cargo_check_args(features: &FeatureSet, bins: &[&BinName]) -> Vec<String> {
    let mut args = vec![
        "check".to_owned(),
        "--manifest-path".to_owned(),
        MATRIX_MANIFEST.to_owned(),
        "--no-default-features".to_owned(),
    ];
    if !features.is_empty() {
        args.push("--features".to_owned());
        args.push(format_features(features));
    }
    for bin in bins {
        args.push("--bin".to_owned());
        args.push(bin.as_inner().clone());
    }
    args
}

enum FailingExpect<'a> {
    ExpectedDiagnostic(&'a DiagnosticNeedle),
    KnownFailure { owner: &'a TaskOwner, diagnostic: &'a DiagnosticNeedle },
}

/// Executes all validated inventory cells against `cargo check`.
fn execute_inventory(
    repo_root: &Path,
    inventory: &ValidatedInventory,
    runner: &mut impl CommandRunner,
) -> Result<usize, String> {
    let cargo = Program::Tool(Tool::Cargo);

    // Group `ok` cells by feature set so Cargo checks all passing bins per slice together.
    let mut ok_batches: BTreeMap<&FeatureSet, Vec<&BinName>> = BTreeMap::new();
    let mut failing_cells: Vec<(&BinName, &FeatureSet, FailingExpect<'_>)> = Vec::new();
    for cell in &inventory.cells {
        match &cell.expect {
            ValidatedExpect::Ok => ok_batches.entry(&cell.features).or_default().push(&cell.bin),
            ValidatedExpect::ExpectedDiagnostic(needle) => {
                failing_cells.push((
                    &cell.bin,
                    &cell.features,
                    FailingExpect::ExpectedDiagnostic(needle),
                ));
            }
            ValidatedExpect::KnownFailure { owner, diagnostic } => {
                failing_cells.push((
                    &cell.bin,
                    &cell.features,
                    FailingExpect::KnownFailure { owner, diagnostic },
                ));
            }
        }
    }

    for (features, bins) in ok_batches {
        let args = build_cargo_check_args(features, &bins);
        let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
        let output = runner.run_output(&cargo, &arg_refs, &[], Some(repo_root))?;
        if !output.success {
            if bins.len() == 1 {
                return Err(format!(
                    "unexpected failure for `{}` under [{}]:\n{}",
                    bins[0].as_inner(),
                    format_features(features),
                    output.stderr.trim()
                ));
            }
            for bin in bins {
                let single_args = build_cargo_check_args(features, &[bin]);
                let single_refs: Vec<&str> = single_args.iter().map(String::as_str).collect();
                let single = runner.run_output(&cargo, &single_refs, &[], Some(repo_root))?;
                if !single.success {
                    return Err(format!(
                        "unexpected failure for `{}` under [{}]:\n{}",
                        bin.as_inner(),
                        format_features(features),
                        single.stderr.trim()
                    ));
                }
            }
            return Err(format!(
                "batch check failed under [{}] but individual checks passed:\n{}",
                format_features(features),
                output.stderr.trim()
            ));
        }
    }

    for (bin, features, expect) in failing_cells {
        let args = build_cargo_check_args(features, &[bin]);
        let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
        let output = runner.run_output(&cargo, &arg_refs, &[], Some(repo_root))?;
        let feats = format_features(features);
        match expect {
            FailingExpect::ExpectedDiagnostic(needle) => {
                if output.success {
                    return Err(format!(
                        "unexpected success of expected-diagnostic cell `{}` under [{feats}]",
                        bin.as_inner()
                    ));
                }
                if !output.stderr.contains(needle.as_inner().as_str()) {
                    return Err(format!(
                        "wrong diagnostic for `{}` under [{feats}]: expected `{}` in stderr:\n{}",
                        bin.as_inner(),
                        needle.as_inner(),
                        output.stderr.trim()
                    ));
                }
            }
            FailingExpect::KnownFailure { owner, diagnostic } => {
                if output.success {
                    return Err(format!(
                        "unexpected success of known-failure cell `{}` under [{feats}] (owner: {})",
                        bin.as_inner(),
                        owner.as_inner()
                    ));
                }
                if !output.stderr.contains(diagnostic.as_inner().as_str()) {
                    return Err(format!(
                        "wrong diagnostic for known-failure `{}` under [{feats}] (owner: {}): \
                         expected `{}` in stderr:\n{}",
                        bin.as_inner(),
                        owner.as_inner(),
                        diagnostic.as_inner(),
                        output.stderr.trim()
                    ));
                }
            }
        }
    }

    Ok(inventory.cells.len())
}

/// Validates and executes the downstream feature-transition inventory under
/// `tests/feature_matrix/`.
pub fn run(repo_root: &Path, runner: &mut impl CommandRunner) -> Result<(), String> {
    let manifest_path = repo_root.join(MATRIX_MANIFEST);
    let inventory_path = repo_root.join(MATRIX_INVENTORY);
    let manifest_raw = fs::read_to_string(&manifest_path)
        .map_err(|e| format!("failed to read {}: {e}", manifest_path.display()))?;
    let inventory_raw = fs::read_to_string(&inventory_path)
        .map_err(|e| format!("failed to read {}: {e}", inventory_path.display()))?;
    let manifest_bins = parse_manifest_bins(&manifest_raw)?;
    let validated = validate_inventory(&manifest_bins, &inventory_raw)?;
    let checked = execute_inventory(repo_root, &validated, runner)?;
    println!("feature-matrix: verified {checked} downstream cells in {MATRIX_DIR}");
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use std::path::Path;

    use super::{
        BinName, Capability, MatrixFeature, execute_inventory, parse_manifest_bins, run,
        validate_inventory,
    };
    use crate::cmd::CommandOutput;
    use crate::cmd::test_support::{FakeRunner, create_valid_fixture_repo};

    fn ok_output(stdout: &str, stderr: &str) -> CommandOutput {
        CommandOutput { success: true, stdout: stdout.to_owned(), stderr: stderr.to_owned() }
    }

    fn fail_output(stdout: &str, stderr: &str) -> CommandOutput {
        CommandOutput { success: false, stdout: stdout.to_owned(), stderr: stderr.to_owned() }
    }

    const VALID_MANIFEST: &str = r#"
[package]
name = "fm"
version = "0.0.0"

[[bin]]
name = "chrono_inline_decl"
path = "src/bin/chrono_inline_decl.rs"

[[bin]]
name = "chrono_inline_serde"
path = "src/bin/chrono_inline_serde.rs"

[[bin]]
name = "manual_serde_refusal_decl"
path = "src/bin/manual_serde_refusal_decl.rs"
"#;

    const VALID_INVENTORY: &str = r#"
[[bins]]
bin = "chrono_inline_decl"
role = "declaration"

[[bins]]
bin = "chrono_inline_serde"
role = "capability_use"
declaration_bin = "chrono_inline_decl"
capability = "serde"

[[bins]]
bin = "manual_serde_refusal_decl"
role = "declaration"
manual_refusal = true

[[transitions]]
bin = "chrono_inline_decl"
from = ["chrono"]
to = ["chrono", "serde"]

[[transitions]]
bin = "manual_serde_refusal_decl"
from = []
to = ["serde"]

[[cells]]
bin = "chrono_inline_decl"
features = ["chrono"]
expect = "ok"

[[cells]]
bin = "chrono_inline_decl"
features = ["chrono", "serde"]
expect = "ok"

[[cells]]
bin = "chrono_inline_serde"
features = ["chrono", "serde"]
expect = "known_failure"
owner = "NH-445"
diagnostic = "the trait bound"

[[cells]]
bin = "manual_serde_refusal_decl"
features = []
expect = "ok"

[[cells]]
bin = "manual_serde_refusal_decl"
features = ["serde"]
expect = "expected_diagnostic"
diagnostic = "__verin_assert_manual_serde"
"#;

    #[test]
    fn validates_checked_in_feature_matrix_inventory() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let manifest_raw = std::fs::read_to_string(repo.join(super::MATRIX_MANIFEST)).unwrap();
        let inventory_raw = std::fs::read_to_string(repo.join(super::MATRIX_INVENTORY)).unwrap();
        let bins = parse_manifest_bins(&manifest_raw).unwrap();
        let validated = validate_inventory(&bins, &inventory_raw).unwrap();
        assert_ne!(validated.cells.len(), 0);
    }

    #[test]
    fn control_reclassifying_inline_date_missing_serde_from_known_failure_to_expected_diagnostic_fails()
     {
        let bins = parse_manifest_bins(VALID_MANIFEST).unwrap();
        // Control: known_failure with owner is allowed.
        assert!(validate_inventory(&bins, VALID_INVENTORY).is_ok());

        // Reclassify chrono_inline_serde from known_failure to expected_diagnostic: must fail!
        let reclassified = VALID_INVENTORY.replace(
            "expect = \"known_failure\"\nowner = \"NH-445\"\ndiagnostic = \"the trait bound\"",
            "expect = \"expected_diagnostic\"\ndiagnostic = \"the trait bound\"",
        );
        let err = validate_inventory(&bins, &reclassified).unwrap_err();
        assert!(err.contains("cannot be expected_diagnostic"), "{err}");
    }

    #[test]
    fn control_reclassifying_refined_index_map_schemars_from_known_failure_to_expected_diagnostic_fails()
     {
        let manifest = parse_manifest_bins(
            r#"
[[bin]]
name = "refined_index_map_decl"
path = "src/bin/refined_index_map_decl.rs"
[[bin]]
name = "refined_index_map_schemars"
path = "src/bin/refined_index_map_schemars.rs"
"#,
        )
        .unwrap();
        let known_failure_inv = r#"
[[bins]]
bin = "refined_index_map_decl"
role = "declaration"

[[bins]]
bin = "refined_index_map_schemars"
role = "capability_use"
declaration_bin = "refined_index_map_decl"
capability = "schemars"

[[transitions]]
bin = "refined_index_map_decl"
from = []
to = ["schemars"]

[[cells]]
bin = "refined_index_map_decl"
features = []
expect = "ok"

[[cells]]
bin = "refined_index_map_decl"
features = ["schemars"]
expect = "ok"

[[cells]]
bin = "refined_index_map_schemars"
features = ["schemars"]
expect = "known_failure"
owner = "NH-456"
diagnostic = "JsonSchema"
"#;
        assert!(validate_inventory(&manifest, known_failure_inv).is_ok());

        let reclassified = known_failure_inv.replace(
            "expect = \"known_failure\"\nowner = \"NH-456\"\ndiagnostic = \"JsonSchema\"",
            "expect = \"expected_diagnostic\"\ndiagnostic = \"JsonSchema\"",
        );
        let err = validate_inventory(&manifest, &reclassified).unwrap_err();
        assert!(err.contains("cannot be expected_diagnostic"), "{err}");
    }

    #[test]
    fn control_non_manual_superset_expected_diagnostic_fails() {
        let bins = parse_manifest_bins(VALID_MANIFEST).unwrap();
        let reclassified = VALID_INVENTORY.replace(
            "[[cells]]\nbin = \"chrono_inline_decl\"\nfeatures = [\"chrono\", \"serde\"]\nexpect = \"ok\"",
            "[[cells]]\nbin = \"chrono_inline_decl\"\nfeatures = [\"chrono\", \"serde\"]\nexpect = \"expected_diagnostic\"\ndiagnostic = \"boom\"",
        );
        let err = validate_inventory(&bins, &reclassified).unwrap_err();
        assert!(err.contains("cannot classify superset"), "{err}");
    }

    #[test]
    fn controls_inventory_structural_failure_kinds() {
        let bins = parse_manifest_bins(VALID_MANIFEST).unwrap();

        // Inventory row without a Cargo.toml bin
        let mut fewer_bins = bins.clone();
        fewer_bins.remove(&BinName::try_new("manual_serde_refusal_decl".to_owned()).unwrap());
        let err = validate_inventory(&fewer_bins, VALID_INVENTORY).unwrap_err();
        assert!(err.contains("has no [[bin]] entry"), "{err}");

        // Cargo.toml bin without an inventory row
        let mut extra_bins = bins.clone();
        extra_bins.insert(BinName::try_new("orphan_bin".to_owned()).unwrap());
        let err = validate_inventory(&extra_bins, VALID_INVENTORY).unwrap_err();
        assert!(err.contains("has no row in"), "{err}");

        // Missing transition target cell
        let missing_target = VALID_INVENTORY.replace(
            "[[cells]]\nbin = \"manual_serde_refusal_decl\"\nfeatures = [\"serde\"]\nexpect = \"expected_diagnostic\"\ndiagnostic = \"__verin_assert_manual_serde\"",
            "",
        );
        let err = validate_inventory(&bins, &missing_target).unwrap_err();
        assert!(err.contains("missing transition target cell"), "{err}");

        // Missing transition baseline cell
        let missing_base = VALID_INVENTORY.replace(
            "[[cells]]\nbin = \"manual_serde_refusal_decl\"\nfeatures = []\nexpect = \"ok\"",
            "",
        );
        let err = validate_inventory(&bins, &missing_base).unwrap_err();
        assert!(err.contains("missing transition baseline cell"), "{err}");

        // Missing capability use cell for accepted declaration
        let missing_cap_use = VALID_INVENTORY.replace(
            "[[cells]]\nbin = \"chrono_inline_serde\"\nfeatures = [\"chrono\", \"serde\"]\nexpect = \"known_failure\"\nowner = \"NH-445\"\ndiagnostic = \"the trait bound\"",
            "[[cells]]\nbin = \"chrono_inline_serde\"\nfeatures = [\"chrono\", \"chrono-serde\"]\nexpect = \"ok\"",
        );
        let err = validate_inventory(&bins, &missing_cap_use).unwrap_err();
        assert!(err.contains("missing `serde` capability_use cell"), "{err}");
    }

    #[test]
    fn controls_runtime_execution_failure_kinds() {
        let bins = parse_manifest_bins(VALID_MANIFEST).unwrap();
        let inv = validate_inventory(&bins, VALID_INVENTORY).unwrap();
        let root = Path::new("/repo");

        // All cells match expected results (3 ok feature sets + 2 failing cells).
        let mut ok_runner = FakeRunner::default();
        ok_runner.push_output(Ok(ok_output("", ""))); // []
        ok_runner.push_output(Ok(ok_output("", ""))); // [chrono]
        ok_runner.push_output(Ok(ok_output("", ""))); // [chrono,serde]
        ok_runner
            .push_output(Ok(fail_output("", "error: the trait bound `InlineBooking: Serialize`")));
        ok_runner.push_output(Ok(fail_output("", "error: __verin_assert_manual_serde")));
        assert_eq!(execute_inventory(root, &inv, &mut ok_runner).unwrap(), 5);

        // Control: declaration compiles while losing required impl (unexpected failure on capability_use).
        let all_ok_inv = validate_inventory(
            &bins,
            &VALID_INVENTORY.replace(
                "expect = \"known_failure\"\nowner = \"NH-445\"\ndiagnostic = \"the trait bound\"",
                "expect = \"ok\"",
            ),
        )
        .unwrap();
        let mut lost_impl = FakeRunner::default();
        lost_impl.push_output(Ok(ok_output("", ""))); // []
        lost_impl.push_output(Ok(ok_output("", ""))); // [chrono]
        // Batch [chrono,serde] (2 bins: decl + serde use) fails; individual checks pinpoint serde use!
        lost_impl.push_output(Ok(fail_output("", "batch err")));
        lost_impl.push_output(Ok(ok_output("", ""))); // chrono_inline_decl compiles!
        lost_impl.push_output(Ok(fail_output("", "the trait bound `InlineBooking: Serialize`")));
        let err = execute_inventory(root, &all_ok_inv, &mut lost_impl).unwrap_err();
        assert!(err.contains("unexpected failure for `chrono_inline_serde`"), "{err}");

        // Control: single-bin ok batch unexpected failure.
        let mut single_fail = FakeRunner::default();
        single_fail.push_output(Ok(fail_output("", "compile boom")));
        let err = execute_inventory(root, &inv, &mut single_fail).unwrap_err();
        assert!(err.contains("unexpected failure for `manual_serde_refusal_decl`"), "{err}");

        // Control: batch fails but every individual check succeeds.
        let mut flake = FakeRunner::default();
        flake.push_output(Ok(ok_output("", "")));
        flake.push_output(Ok(ok_output("", "")));
        flake.push_output(Ok(fail_output("", "transient")));
        flake.push_output(Ok(ok_output("", "")));
        flake.push_output(Ok(ok_output("", "")));
        let err = execute_inventory(root, &all_ok_inv, &mut flake).unwrap_err();
        assert!(err.contains("batch check failed"), "{err}");

        // Control: unexpected success of known-failure cell.
        let mut kf_pass = FakeRunner::default();
        kf_pass.push_output(Ok(ok_output("", "")));
        kf_pass.push_output(Ok(ok_output("", "")));
        kf_pass.push_output(Ok(ok_output("", "")));
        kf_pass.push_output(Ok(ok_output("", "")));
        let err = execute_inventory(root, &inv, &mut kf_pass).unwrap_err();
        assert!(err.contains("unexpected success of known-failure cell"), "{err}");

        // Control: wrong diagnostic for known-failure cell.
        let mut kf_wrong = FakeRunner::default();
        kf_wrong.push_output(Ok(ok_output("", "")));
        kf_wrong.push_output(Ok(ok_output("", "")));
        kf_wrong.push_output(Ok(ok_output("", "")));
        kf_wrong.push_output(Ok(fail_output("", "unrelated error")));
        let err = execute_inventory(root, &inv, &mut kf_wrong).unwrap_err();
        assert!(err.contains("wrong diagnostic for known-failure"), "{err}");

        // Control: unexpected success of expected-diagnostic cell.
        let mut ed_pass = FakeRunner::default();
        ed_pass.push_output(Ok(ok_output("", "")));
        ed_pass.push_output(Ok(ok_output("", "")));
        ed_pass.push_output(Ok(ok_output("", "")));
        ed_pass.push_output(Ok(fail_output("", "the trait bound")));
        ed_pass.push_output(Ok(ok_output("", "")));
        let err = execute_inventory(root, &inv, &mut ed_pass).unwrap_err();
        assert!(err.contains("unexpected success of expected-diagnostic cell"), "{err}");

        // Control: wrong diagnostic for expected-diagnostic cell.
        let mut ed_wrong = FakeRunner::default();
        ed_wrong.push_output(Ok(ok_output("", "")));
        ed_wrong.push_output(Ok(ok_output("", "")));
        ed_wrong.push_output(Ok(ok_output("", "")));
        ed_wrong.push_output(Ok(fail_output("", "the trait bound")));
        ed_wrong.push_output(Ok(fail_output("", "different error")));
        let err = execute_inventory(root, &inv, &mut ed_wrong).unwrap_err();
        assert!(err.contains("wrong diagnostic for `manual_serde_refusal_decl`"), "{err}");
    }

    #[test]
    fn validates_all_parser_error_and_edge_paths() {
        // Capability activation across all feature variants.
        let all_feats = MatrixFeature::members().iter().copied().collect();
        assert!(Capability::Serde.enabled_by(&all_feats));
        assert!(Capability::Schemars.enabled_by(&all_feats));
        assert!(Capability::Proptest.enabled_by(&all_feats));
        assert!(!Capability::Serde.enabled_by(&[MatrixFeature::Chrono].into_iter().collect()));
        assert!(!Capability::Schemars.enabled_by(&[MatrixFeature::Serde].into_iter().collect()));
        assert!(!Capability::Proptest.enabled_by(&[MatrixFeature::Serde].into_iter().collect()));

        // Manifest parsing errors.
        assert!(parse_manifest_bins("not = [valid").is_err());
        assert!(parse_manifest_bins("[package]\nname = \"x\"").is_err());
        assert!(parse_manifest_bins("bin = [1]").is_err());
        assert!(parse_manifest_bins("[[bin]]\nname = 1").is_err());
        assert!(parse_manifest_bins("[[bin]]\nname = \"bad name\"").is_err());
        assert!(parse_manifest_bins("[[bin]]\nname = \"a\"\n[[bin]]\nname = \"a\"").is_err());

        // Fixture run happy path + missing files.
        let dir = create_valid_fixture_repo("fm_run");
        let mut runner = FakeRunner::default();
        runner.push_output(Ok(ok_output("", "")));
        run(dir.path(), &mut runner).unwrap();

        std::fs::remove_file(dir.path().join(super::MATRIX_INVENTORY)).unwrap();
        assert!(run(dir.path(), &mut runner).is_err());
        std::fs::remove_file(dir.path().join(super::MATRIX_MANIFEST)).unwrap();
        assert!(run(dir.path(), &mut runner).is_err());
    }

    #[test]
    fn validates_bin_entry_errors() {
        let one_bin = parse_manifest_bins("[[bin]]\nname = \"a\"\n[[bin]]\nname = \"b\"").unwrap();

        for bad in [
            "not = [valid",
            "bins = []",
            "transitions = []\ncells = []\n[[bins]]\nbin = \"a\"\nrole = \"bogus\"",
            "transitions = []\ncells = []\n[[bins]]\nbin = \"a\"\nrole = \"declaration\"\nmanual_refusal = \"yes\"",
            "transitions = []\ncells = []\n[[bins]]\nbin = \"a\"\nrole = \"declaration\"\ndeclaration_bin = 1",
            "transitions = []\ncells = []\n[[bins]]\nbin = \"a\"\nrole = \"declaration\"\nopt_out_capabilities = 1",
            "transitions = []\ncells = []\n[[bins]]\nbin = \"a\"\nrole = \"declaration\"\nopt_out_capabilities = [1]",
            "transitions = []\ncells = []\n[[bins]]\nbin = \"a\"\nrole = \"declaration\"\ndeclaration_bin = \"x\"",
            "transitions = []\ncells = []\n[[bins]]\nbin = \"a\"\nrole = \"declaration\"\ncapability = \"serde\"",
            "transitions = []\ncells = []\n[[bins]]\nbin = \"a\"\nrole = \"declaration\"\nopt_out_capabilities = [\"bogus\"]",
            "transitions = []\ncells = []\n[[bins]]\nbin = \"a\"\nrole = \"declaration\"\nopt_out_capabilities = [\"serde\", \"serde\"]",
            "transitions = []\ncells = []\n[[bins]]\nbin = \"a\"\nrole = \"capability_use\"\nmanual_refusal = true",
            "transitions = []\ncells = []\n[[bins]]\nbin = \"a\"\nrole = \"capability_use\"\nopt_out_capabilities = [\"serde\"]",
            "transitions = []\ncells = []\n[[bins]]\nbin = \"a\"\nrole = \"capability_use\"",
            "transitions = []\ncells = []\n[[bins]]\nbin = \"a\"\nrole = \"capability_use\"\ndeclaration_bin = \"bad name\"\ncapability = \"serde\"",
            "transitions = []\ncells = []\n[[bins]]\nbin = \"a\"\nrole = \"capability_use\"\ndeclaration_bin = \"b\"",
            "transitions = []\ncells = []\n[[bins]]\nbin = \"a\"\nrole = \"capability_use\"\ndeclaration_bin = \"b\"\ncapability = \"bogus\"",
            "transitions = []\ncells = []\n[[bins]]\nbin = \"a\"\nrole = \"declaration\"\n[[bins]]\nbin = \"a\"\nrole = \"declaration\"",
            "transitions = []\ncells = []\n[[bins]]\nbin = \"a\"\nrole = \"capability_use\"\ndeclaration_bin = \"missing\"\ncapability = \"serde\"\n[[bins]]\nbin = \"b\"\nrole = \"declaration\"",
            "transitions = []\ncells = []\n[[bins]]\nbin = \"a\"\nrole = \"declaration\"\n[[bins]]\nbin = \"b\"\nrole = \"capability_use\"\ndeclaration_bin = \"a\"\ncapability = \"serde\"\n[[bins]]\nbin = \"c\"\nrole = \"capability_use\"\ndeclaration_bin = \"a\"\ncapability = \"serde\"",
        ] {
            assert!(validate_inventory(&one_bin, bad).is_err(), "expected err for: {bad}");
        }
    }

    #[test]
    fn validates_cell_and_transition_errors() {
        let one_bin = parse_manifest_bins("[[bin]]\nname = \"a\"\n[[bin]]\nname = \"b\"").unwrap();
        let two_decls = r#"
[[bins]]
bin = "a"
role = "declaration"

[[bins]]
bin = "b"
role = "capability_use"
declaration_bin = "a"
capability = "serde"
"#;
        for (prefix, bad_tail) in [
            ("transitions = []", "[[cells]]\nbin = \"unknown\"\nfeatures = []\nexpect = \"ok\""),
            ("transitions = []", "[[cells]]\nbin = \"a\"\nexpect = \"ok\""),
            ("transitions = []", "[[cells]]\nbin = \"a\"\nfeatures = [\"bogus\"]\nexpect = \"ok\""),
            (
                "transitions = []",
                "[[cells]]\nbin = \"a\"\nfeatures = [\"serde\", \"serde\"]\nexpect = \"ok\"",
            ),
            ("transitions = []", "[[cells]]\nbin = \"a\"\nfeatures = []\nexpect = \"bogus\""),
            (
                "transitions = []",
                "[[cells]]\nbin = \"a\"\nfeatures = []\nexpect = \"ok\"\nowner = \"X\"",
            ),
            (
                "transitions = []",
                "[[cells]]\nbin = \"a\"\nfeatures = []\nexpect = \"ok\"\ndiagnostic = \"d\"",
            ),
            (
                "transitions = []",
                "[[cells]]\nbin = \"a\"\nfeatures = []\nexpect = \"expected_diagnostic\"\nowner = \"X\"\ndiagnostic = \"d\"",
            ),
            (
                "transitions = []",
                "[[cells]]\nbin = \"a\"\nfeatures = []\nexpect = \"expected_diagnostic\"",
            ),
            (
                "transitions = []",
                "[[cells]]\nbin = \"a\"\nfeatures = []\nexpect = \"expected_diagnostic\"\ndiagnostic = \"\"",
            ),
            (
                "transitions = []",
                "[[cells]]\nbin = \"a\"\nfeatures = []\nexpect = \"known_failure\"",
            ),
            (
                "transitions = []",
                "[[cells]]\nbin = \"a\"\nfeatures = []\nexpect = \"known_failure\"\nowner = \"bad owner\"\ndiagnostic = \"d\"",
            ),
            (
                "transitions = []",
                "[[cells]]\nbin = \"a\"\nfeatures = []\nexpect = \"known_failure\"\nowner = \"NH-1\"",
            ),
            (
                "transitions = []",
                "[[cells]]\nbin = \"a\"\nfeatures = []\nexpect = \"known_failure\"\nowner = \"NH-1\"\ndiagnostic = \"\"",
            ),
            (
                "transitions = []",
                "[[cells]]\nbin = \"a\"\nfeatures = []\nexpect = \"ok\"\n[[cells]]\nbin = \"a\"\nfeatures = []\nexpect = \"ok\"",
            ),
            ("transitions = []", "[[cells]]\nbin = \"a\"\nfeatures = []\nexpect = \"ok\""),
        ] {
            let full = format!("{prefix}\n{two_decls}\n{bad_tail}");
            assert!(validate_inventory(&one_bin, &full).is_err(), "expected err for: {bad_tail}");
        }
    }

    #[test]
    fn validates_transition_and_capability_errors() {
        let one_bin = parse_manifest_bins("[[bin]]\nname = \"a\"\n[[bin]]\nname = \"b\"").unwrap();
        let two_decls = r#"
[[bins]]
bin = "a"
role = "declaration"

[[bins]]
bin = "b"
role = "capability_use"
declaration_bin = "a"
capability = "serde"
"#;
        for (prefix, bad_tail) in [
            (
                "",
                "[[transitions]]\nbin = \"b\"\nfrom = []\nto = [\"serde\"]\n[[cells]]\nbin = \"a\"\nfeatures = []\nexpect = \"ok\"\n[[cells]]\nbin = \"b\"\nfeatures = [\"serde\"]\nexpect = \"ok\"",
            ),
            (
                "",
                "[[transitions]]\nbin = \"a\"\nfrom = [\"serde\"]\nto = [\"serde\"]\n[[cells]]\nbin = \"a\"\nfeatures = [\"serde\"]\nexpect = \"ok\"\n[[cells]]\nbin = \"b\"\nfeatures = [\"serde\"]\nexpect = \"ok\"",
            ),
            (
                "",
                "[[transitions]]\nbin = \"a\"\nfrom = [\"chrono\"]\nto = [\"decimal\", \"serde\"]\n[[cells]]\nbin = \"a\"\nfeatures = [\"chrono\"]\nexpect = \"ok\"\n[[cells]]\nbin = \"a\"\nfeatures = [\"decimal\", \"serde\"]\nexpect = \"ok\"\n[[cells]]\nbin = \"b\"\nfeatures = [\"decimal\", \"serde\"]\nexpect = \"ok\"",
            ),
            (
                "",
                "[[transitions]]\nbin = \"a\"\nfrom = []\nto = [\"serde\"]\n[[transitions]]\nbin = \"a\"\nfrom = []\nto = [\"serde\"]\n[[cells]]\nbin = \"a\"\nfeatures = []\nexpect = \"ok\"\n[[cells]]\nbin = \"a\"\nfeatures = [\"serde\"]\nexpect = \"ok\"\n[[cells]]\nbin = \"b\"\nfeatures = [\"serde\"]\nexpect = \"ok\"",
            ),
            (
                "transitions = []",
                "[[cells]]\nbin = \"a\"\nfeatures = []\nexpect = \"ok\"\n[[cells]]\nbin = \"b\"\nfeatures = []\nexpect = \"ok\"",
            ),
            (
                "transitions = []",
                "[[cells]]\nbin = \"a\"\nfeatures = []\nexpect = \"ok\"\n[[cells]]\nbin = \"b\"\nfeatures = [\"serde\"]\nexpect = \"ok\"",
            ),
        ] {
            let full = format!("{prefix}\n{two_decls}\n{bad_tail}");
            assert!(validate_inventory(&one_bin, &full).is_err(), "expected err for: {bad_tail}");
        }

        // Fail-closed capability enforcement: missing capability_use bin for
        // an accepted declaration fails even with no opt-in list.
        let missing_use_bin_manifest = parse_manifest_bins("[[bin]]\nname = \"a\"").unwrap();
        let missing_use_bin_inv = r#"
transitions = []

[[bins]]
bin = "a"
role = "declaration"

[[cells]]
bin = "a"
features = ["schemars"]
expect = "ok"
"#;
        let err = validate_inventory(&missing_use_bin_manifest, missing_use_bin_inv).unwrap_err();
        assert!(err.contains("requires `schemars` capability_use bin"), "{err}");
    }

    #[test]
    fn validates_opt_out_multi_cell_transitions_and_feature_implications() {
        let missing_use_bin_manifest = parse_manifest_bins("[[bin]]\nname = \"a\"").unwrap();

        // Explicit opt_out_capabilities allows an opted-out capability.
        let opted_out_inv = r#"
transitions = []

[[bins]]
bin = "a"
role = "declaration"
opt_out_capabilities = ["schemars"]

[[cells]]
bin = "a"
features = ["schemars"]
expect = "ok"
"#;
        assert!(validate_inventory(&missing_use_bin_manifest, opted_out_inv).is_ok());

        // Multi-cell declaration with no [[transitions]] row must fail.
        let no_transition_inv = r#"
transitions = []

[[bins]]
bin = "a"
role = "declaration"

[[cells]]
bin = "a"
features = ["chrono"]
expect = "ok"

[[cells]]
bin = "a"
features = ["url", "serde"]
expect = "known_failure"
owner = "NH-1"
diagnostic = "boom"
"#;
        let err = validate_inventory(&missing_use_bin_manifest, no_transition_inv).unwrap_err();
        assert!(err.contains("no `[[transitions]]` row"), "{err}");

        // Multi-cell declaration with a valid transition and disjoint known_failure passes.
        let disjoint_inv = r#"
[[bins]]
bin = "a"
role = "declaration"

[[transitions]]
bin = "a"
from = ["chrono"]
to = ["chrono", "url"]

[[cells]]
bin = "a"
features = ["chrono"]
expect = "ok"

[[cells]]
bin = "a"
features = ["chrono", "url"]
expect = "ok"

[[cells]]
bin = "a"
features = ["url", "serde"]
expect = "known_failure"
owner = "NH-1"
diagnostic = "boom"
"#;
        assert!(validate_inventory(&missing_use_bin_manifest, disjoint_inv).is_ok());

        // Feature implication closure: chrono-serde/decimal-serde/url-serde/uuid-serde.
        for implied in [
            MatrixFeature::ChronoSerde,
            MatrixFeature::DecimalSerde,
            MatrixFeature::UrlSerde,
            MatrixFeature::UuidSerde,
        ] {
            let eff = super::effective_features(&[implied].into_iter().collect());
            assert!(eff.contains(&MatrixFeature::Serde));
            assert_eq!(eff.len(), 3);
        }
    }
}
