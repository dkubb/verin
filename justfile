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

# Run Verus formal verification on verin-core and downstream verus_consumer
verus:
    #!/usr/bin/env bash
    set -euo pipefail
    if [[ -d "$PWD/.tools/verus-arm64-macos" ]]; then
        export PATH="$PWD/.tools/verus-arm64-macos:$PATH"
    fi
    out_core=$(cargo-verus verify -p verin-core --no-default-features --features verus 2>&1)
    echo "$out_core"
    if grep -q "automatically chose triggers" <<<"$out_core"; then
        echo "ERROR: verin-core emitted auto-chosen trigger notes" >&2
        exit 1
    fi
    out_consumer=$(cargo-verus verify --manifest-path tests/verus_consumer/Cargo.toml 2>&1)
    echo "$out_consumer"
    if grep -q "automatically chose triggers" <<<"$out_consumer"; then
        echo "ERROR: verus_consumer emitted auto-chosen trigger notes" >&2
        exit 1
    fi

# Generate llms-full.txt bundle from README.md, SKILL.md, and examples/*.rs
llms-full:
    rust-script scripts/gen_llms_full.rs

# Verify llms-full.txt is up to date
llms-full-check:
    rust-script scripts/gen_llms_full.rs --check

# Verify twin downstream consumers (plain Rust with zero vstd + Verus consumer)
consumers: verus
    #!/usr/bin/env bash
    set -euo pipefail
    cargo test --manifest-path tests/plain_consumer/Cargo.toml
    if cargo tree --manifest-path tests/plain_consumer/Cargo.toml | grep -q "vstd"; then
        echo "ERROR: plain_consumer pulled vstd into its dependency tree" >&2
        exit 1
    fi
    echo "plain_consumer: passed with 0 vstd dependencies"

# Full PR verification gate
ci: fmt-check lint verify test examples doc-build docs llms-full-check
