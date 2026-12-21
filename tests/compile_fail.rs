//! Compile-fail UI tests verifying interior-mutability rejection, phase
//! separation (`Normalize` vs `Predicate`), and custom diagnostics.

use std::fs;
use std::path::PathBuf;

#[allow(clippy::expect_used)]
fn collect_rs_fixtures(dir: &str) -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = fs::read_dir(dir)
        .expect("read ui fixture directory")
        .filter_map(|entry| {
            let path = entry.expect("ui directory entry").path();
            let is_rs = path.extension().is_some_and(|ext| ext == "rs");
            if !is_rs {
                return None;
            }
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
            let requires_uuid_feature = matches!(
                name,
                "uuid_valid.rs"
                    | "reject_uuid_gate_invalid_version.rs"
                    | "reject_uuid_wrong_carrier.rs"
            );
            if requires_uuid_feature && !cfg!(feature = "uuid") {
                return None;
            }
            let requires_serde_feature = matches!(
                name,
                "reject_distinct_nested_option.rs"
                    | "reject_distinct_unit_option.rs"
                    | "reject_distinct_lossy_struct.rs"
                    | "reject_distinct_by_without_wire_key_preserving.rs"
                    | "reject_distinct_aliased_wire_marker.rs"
                    | "reject_hidden_wire_marker.rs"
                    | "hidden_wire_marker_bound.rs"
            );
            if requires_serde_feature && !cfg!(feature = "serde") {
                return None;
            }
            let requires_decimal_serde_feature =
                matches!(name, "reject_non_injective_wire_markers.rs");
            if requires_decimal_serde_feature && !cfg!(feature = "decimal-serde") {
                return None;
            }
            if name == "reject_distinct_raw_url.rs" && !cfg!(feature = "url-serde") {
                return None;
            }
            let requires_unicode_feature = matches!(name, "reject_non_idempotent_chain.rs");
            if requires_unicode_feature && !cfg!(feature = "unicode") {
                return None;
            }
            Some(path)
        })
        .collect();
    paths.sort();
    paths
}

#[test]
fn compile_fail_guards() {
    let t = trybuild::TestCases::new();
    for path in collect_rs_fixtures("tests/ui") {
        t.compile_fail(path);
    }
    for path in collect_rs_fixtures("tests/ui/pass") {
        t.pass(path);
    }
}
