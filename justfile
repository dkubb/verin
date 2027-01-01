set shell := ["bash", "--noprofile", "--norc", "-o", "errexit", "-o", "errtrace", "-o", "nounset", "-o", "pipefail", "-c"]

default:
    just --list

# Fast type-check across workspace and xtask
check:
    cargo xtask check

# Check rustfmt formatting across workspace and xtask
fmt-check:
    cargo xtask fmt-check

# Run clippy across all-features, no-default-features, and xtask
lint:
    cargo xtask lint

# Check bounded workspace feature-combination compile matrix
feature-matrix:
    cargo xtask feature-matrix

# Run unit, integration, and doc tests across workspace and xtask
test:
    cargo xtask test

# Run trybuild compile-fail and pass UI suite
ui-tests:
    cargo xtask ui-tests

# Build and run every registered example under minimal and all features
examples:
    cargo xtask examples

# Check markdown formatting with mado
docs:
    cargo xtask docs

# Verify rustdoc builds cleanly without warnings
doc-build:
    cargo xtask doc-build

# Run AST hygiene and Verus TCB manifest verifier
verify:
    cargo xtask verify

# Validate plan.yaml schema, acyclicity, and task evidence
plan-check:
    cargo xtask plan-check

# Run shellcheck, shfmt, and strict-shell parity checks
shell-lint:
    cargo xtask shell-lint

# Enforce 100.00% 4-axis coverage via llvm-cov JSON
coverage:
    cargo xtask coverage

# Regenerate llms-full.txt bundle from docs and examples
llms-full:
    cargo xtask llms-full

# Verify llms-full.txt is up to date
llms-full-check:
    cargo xtask llms-full-check

# Run the full local PR verification gate
ci:
    cargo xtask ci

# Run Verus formal verification on verin-core
verus-core:
    cargo xtask verus-core

# Verify verus_consumer with Verus and run its Rust tests
verus-consumer:
    cargo xtask verus-consumer

# Run Verus formal verification on verin-core and verus_consumer
verus:
    cargo xtask verus

# Verify plain_consumer and no_std_consumer (zero vstd)
plain-consumers:
    cargo xtask plain-consumers

# Verify all three downstream consumers (Verus, plain, no_std)
consumers:
    cargo xtask consumers

# Run cargo-deny supply-chain license and advisory check
deny:
    cargo xtask deny

# Verify MSRV 1.100.1 on standalone plain_consumer
msrv:
    cargo xtask msrv

# Run Kani CBMC bit-precise proofs on verin-core
kani:
    cargo xtask kani

# Run skills/verin-to-rust differential property tests
skill-diff:
    cargo xtask skill-diff

# Run workspace cargo-mutants sweep (opt-in)
[positional-arguments]
mutants *args:
    cargo xtask mutants "$@"

# Run Verus proof-mutation sweep (opt-in)
[positional-arguments]
verus-mutants *args:
    cargo xtask verus-mutants "$@"

# Run diff-scoped RTI isolated coverage/mutation audit (opt-in)
[positional-arguments]
rti *args:
    cargo xtask rti "$@"

# Run full-workspace RTI isolated coverage/mutation audit (opt-in)
[positional-arguments]
rti-all *args:
    cargo xtask rti-all "$@"

# Run differential cargo-fuzz targets (default: all, 15s; opt-in)
[positional-arguments]
fuzz target="all" seconds="15":
    cargo xtask fuzz "$1" "$2"

# Run skills/verin-to-rust fuzz target (default: 15s; opt-in)
[positional-arguments]
skill-fuzz seconds="15":
    cargo xtask skill-fuzz "$1"
