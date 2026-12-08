set shell := ["bash", "--noprofile", "--norc", "-o", "errexit", "-o", "errtrace", "-o", "nounset", "-o", "pipefail", "-c"]

default:
    just --list

# Fast type-check across workspace
check:
    cargo check --workspace --all-targets

# Format check
fmt-check:
    cargo fmt --all -- --check

# Clippy lint gate across workspace
lint:
    cargo clippy --workspace --all-targets -- -D warnings

# Run unit, integration, and doc tests
test:
    cargo test --workspace --all-features

# Build and run registered examples
examples:
    cargo test --examples --all-features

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
