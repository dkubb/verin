set shell := ["bash", "--noprofile", "--norc", "-o", "errexit", "-o", "errtrace", "-o", "nounset", "-o", "pipefail", "-c"]

default:
    just --list

# Fast type-check across workspace
check:
    cargo check --workspace --all-targets --all-features

# Format check
fmt-check:
    cargo fmt --all -- --check

# Clippy lint gate across workspace
lint:
    cargo clippy --workspace --all-targets --all-features -- -D warnings
    cargo clippy --workspace --no-default-features -- -D warnings

# Run unit, integration, and doc tests
test:
    cargo test --workspace --all-features

# Build and execute every registered example
examples:
    #!/usr/bin/env bash
    set -euo pipefail
    for ex in $(awk '/^\[\[example\]\]/{f=1;next} f && /^name =/{gsub(/"/,"",$3); print $3; f=0}' Cargo.toml); do
        echo "Running example: $ex"
        cargo run --quiet --all-features --example "$ex"
    done

# Check markdown documentation formatting
docs:
    mado check $(git ls-files '*.md') </dev/null

# Verify rustdoc builds cleanly without warnings
doc-build:
    RUSTDOCFLAGS="-D warnings" cargo doc --workspace --all-features --no-deps

# Run AST hygiene & invariant checks
verify:
    rust-script scripts/verify.rs

# Enforce 100.00% coverage (regions, functions, lines)
coverage:
    cargo llvm-cov --workspace --all-features --fail-under-regions 100 --fail-under-functions 100 --fail-under-lines 100

# Full PR verification gate
ci: fmt-check lint verify test examples doc-build docs
