#!/usr/bin/env rust-script
//! Deterministic generator and freshness checker for `llms-full.txt`.
//!
//! Usage:
//! - `rust-script scripts/gen_llms_full.rs`          -> writes `llms-full.txt`
//! - `rust-script scripts/gen_llms_full.rs --check`  -> exits non-zero if stale

use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;

fn build_bundle() -> Result<String, String> {
    let mut out = String::new();
    out.push_str("# verin — Complete LLM Reference\n\n");
    out.push_str(
        "Generated from `README.md`, `skills/verin/SKILL.md`, and `examples/*.rs` via `scripts/gen_llms_full.rs`.\n\n",
    );

    for doc in ["README.md", "skills/verin/SKILL.md"] {
        let content = fs::read_to_string(doc).map_err(|e| format!("read {doc}: {e}"))?;
        out.push_str(&format!("<!-- BEGIN {doc} -->\n"));
        out.push_str(content.trim_end());
        out.push_str(&format!("\n<!-- END {doc} -->\n\n"));
    }

    let mut examples: Vec<PathBuf> = fs::read_dir("examples")
        .map_err(|e| format!("read examples/: {e}"))?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|p| p.extension().is_some_and(|ext| ext == "rs"))
        .collect();
    examples.sort();

    out.push_str("## Runnable Examples\n\n");
    for path in examples {
        let rel = path.to_string_lossy().replace('\\', "/");
        let content = fs::read_to_string(&path).map_err(|e| format!("read {rel}: {e}"))?;
        out.push_str(&format!("### `{rel}`\n\n```rust\n"));
        out.push_str(content.trim_end());
        out.push_str("\n```\n\n");
    }

    Ok(out)
}

fn main() -> ExitCode {
    let check_mode = env::args().skip(1).any(|a| a == "--check");
    let expected = match build_bundle() {
        Ok(s) => s,
        Err(err) => {
            eprintln!("gen_llms_full error: {err}");
            return ExitCode::FAILURE;
        }
    };

    if check_mode {
        match fs::read_to_string("llms-full.txt") {
            Ok(actual) if actual == expected => {
                println!("llms-full.txt is up to date ({} bytes)", actual.len());
                ExitCode::SUCCESS
            }
            Ok(_) => {
                eprintln!("llms-full.txt is stale; run `just llms-full` to regenerate");
                ExitCode::FAILURE
            }
            Err(err) => {
                eprintln!("failed to read llms-full.txt: {err}");
                ExitCode::FAILURE
            }
        }
    } else {
        match fs::write("llms-full.txt", &expected) {
            Ok(()) => {
                println!("wrote llms-full.txt ({} bytes)", expected.len());
                ExitCode::SUCCESS
            }
            Err(err) => {
                eprintln!("failed to write llms-full.txt: {err}");
                ExitCode::FAILURE
            }
        }
    }
}
