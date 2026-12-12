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
