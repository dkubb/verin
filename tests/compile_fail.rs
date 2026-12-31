//! Compile-fail UI tests verifying interior-mutability rejection, phase
//! separation (`Normalize` vs `Predicate`), and custom diagnostics.

use std::ffi::OsString;
use std::fs;
use std::path::PathBuf;

fn emit_opt_out_fixture_enabled(name: &str) -> bool {
    let any_emit_feature =
        cfg!(feature = "serde") || cfg!(feature = "schemars") || cfg!(feature = "proptest");
    match name {
        "reject_emit_opt_out_proptest_no_features.rs"
        | "reject_emit_opt_out_serde_no_features.rs"
        | "reject_emit_opt_out_schemars_no_features.rs"
        | "reject_model_inline_borrowed_str_no_features.rs"
        | "reject_refined_boundary_flags_no_features.rs"
        | "reject_array_over_32_no_features.rs"
        | "reject_derive_value_boundary_flags_no_features.rs" => !any_emit_feature,
        "reject_refined_boundary_flags_all_features.rs"
        | "reject_array_over_32_all_features.rs"
        | "reject_derive_value_boundary_flags_all_features.rs" => {
            cfg!(feature = "serde") && cfg!(feature = "schemars") && cfg!(feature = "proptest")
        }
        "reject_manual_proptest_missing_impl.rs"
        | "reject_emit_opt_out_proptest_all_features.rs" => cfg!(feature = "proptest"),
        "reject_manual_serde_missing_impl.rs" | "reject_emit_opt_out_serde_all_features.rs" => {
            cfg!(feature = "serde")
        }
        "reject_manual_schemars_missing_impl.rs"
        | "reject_emit_opt_out_schemars_all_features.rs"
        | "reject_model_inline_borrowed_str_all_features.rs" => cfg!(feature = "schemars"),
        _ => true,
    }
}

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
            let requires_chrono_feature = matches!(
                name,
                "date_domain_valid.rs"
                    | "reject_date_domain_wrong_carrier.rs"
                    | "date_distinct_vec_within_cardinality.rs"
                    | "reject_date_distinct_vec_exceeds_cardinality.rs"
                    | "date_map_len_entries_within_cardinality.rs"
                    | "reject_date_map_len_entries_exceeds_cardinality.rs"
                    | "date_model_len_entries_within_cardinality.rs"
                    | "reject_date_model_len_entries_exceeds_cardinality.rs"
            );
            if requires_chrono_feature && !cfg!(feature = "chrono") {
                return None;
            }
            let requires_serde_feature = matches!(
                name,
                "reject_distinct_nested_option.rs"
                    | "reject_distinct_unit_option.rs"
                    | "reject_distinct_lossy_struct.rs"
                    | "reject_distinct_socket_addr.rs"
                    | "reject_distinct_by_without_wire_key_preserving.rs"
            );
            if requires_serde_feature && !cfg!(feature = "serde") {
                return None;
            }
            let requires_decimal_feature = matches!(
                name,
                "reject_non_injective_wire_markers.rs"
                    | "reject_decimal_float_bound_suffix.rs"
                    | "reject_decimal_int_bound_suffix.rs"
                    | "reject_decimal_reversed_range.rs"
            );
            if requires_decimal_feature && !cfg!(feature = "decimal") {
                return None;
            }
            if name == "reject_distinct_raw_url.rs"
                && !(cfg!(feature = "url") && cfg!(feature = "serde"))
            {
                return None;
            }
            if matches!(
                name,
                "reject_model_borrowed_str.rs"
                    | "reject_collection_borrowed_str.rs"
                    | "reject_generic_distinct_model_default.rs"
            ) && !(cfg!(feature = "serde") && cfg!(feature = "proptest"))
            {
                return None;
            }
            if !emit_opt_out_fixture_enabled(name) {
                return None;
            }
            if name == "reject_model_raw_carriers.rs"
                && !(cfg!(feature = "chrono")
                    && cfg!(feature = "decimal")
                    && cfg!(feature = "uuid")
                    && cfg!(feature = "url")
                    && cfg!(feature = "proptest")
                    && cfg!(feature = "schemars"))
            {
                return None;
            }
            if name == "reject_collection_raw_carriers.rs"
                && !(cfg!(feature = "chrono")
                    && cfg!(feature = "decimal")
                    && cfg!(feature = "proptest")
                    && cfg!(feature = "schemars"))
            {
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

fn compiler(get: impl Fn(&'static str) -> Option<OsString>) -> OsString {
    get("RUSTC").or_else(|| get("CARGO_BUILD_RUSTC")).unwrap_or_else(|| OsString::from("rustc"))
}

#[test]
fn compiler_precedence() {
    assert_eq!(compiler(|_| None), "rustc");
    assert_eq!(
        compiler(|key| (key == "CARGO_BUILD_RUSTC").then(|| OsString::from("configured"))),
        "configured"
    );
    assert_eq!(compiler(|key| Some(OsString::from(key))), "RUSTC");
}

#[test]
fn compile_fail_guards() -> Result<(), String> {
    // Installed `rust-src` appends stdlib source excerpts to otherwise identical diagnostics.
    let rustc = compiler(std::env::var_os);
    let advice =
        "Select the pinned Rust toolchain without rust-src. Check RUSTC and CARGO_BUILD_RUSTC.";
    let output = std::process::Command::new(&rustc)
        .args(["--print", "sysroot"])
        .output()
        .map_err(|err| format!("{rustc:?} --print sysroot failed: {err}. {advice}"))?;
    if !output.status.success() {
        return Err(format!(
            "{rustc:?} --print sysroot failed with {}: {}. {advice}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim_end()
        ));
    }
    let stdout = String::from_utf8(output.stdout)
        .map_err(|err| format!("{rustc:?} returned an invalid sysroot: {err}. {advice}"))?;
    let sysroot = stdout.lines().next().unwrap_or_default();
    if sysroot.is_empty() {
        return Err(format!("{rustc:?} returned an empty sysroot. {advice}"));
    }
    let core = PathBuf::from(sysroot).join("lib/rustlib/src/rust/library/core/src/lib.rs");
    if core.try_exists().map_err(|err| {
        format!("{rustc:?} (sysroot {sysroot}): cannot inspect {}: {err}. {advice}", core.display())
    })? {
        return Err(format!(
            "UI snapshots require a compiler without rust-src. Found sources for {rustc:?} \
             in sysroot {sysroot}. Remove rust-src from that toolchain. {advice}"
        ));
    }

    let t = trybuild::TestCases::new();
    for path in collect_rs_fixtures("tests/ui") {
        t.compile_fail(path);
    }
    for path in collect_rs_fixtures("tests/ui/pass") {
        t.pass(path);
    }
    Ok(())
}
