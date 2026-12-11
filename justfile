set shell := ["bash", "--noprofile", "--norc", "-o", "errexit", "-o", "errtrace", "-o", "nounset", "-o", "pipefail", "-c"]

default:
    just --list

# Fast type-check across workspace and xtask
check:
    cargo xtask check

# Format check across workspace and xtask
fmt-check:
    cargo xtask fmt-check

# Clippy lint gate across workspace and xtask
lint:
    cargo xtask lint

# Run unit, integration, and doc tests across all-features, minimal features, and xtask
test:
    cargo xtask test

# Run trybuild compile-fail and pass UI suite
ui-tests:
    cargo xtask ui-tests

# Build and execute every registered example under minimal required-features and all-features
examples:
    cargo xtask examples

# Check markdown documentation formatting
docs:
    cargo xtask docs

# Verify rustdoc builds cleanly without warnings
doc-build:
    cargo xtask doc-build

# Run AST hygiene and Verus TCB manifest verifier
verify:
    cargo xtask verify

# Run strictest shellcheck, shfmt, and strict-shell parity checks
shell-lint:
    cargo xtask shell-lint

# Enforce 100.00% 4-axis coverage (regions, functions, lines, branches) via llvm-cov JSON
coverage:
    cargo xtask coverage

# Run Verus formal verification on verin-core
verus-core:
    cargo xtask verus-core

# Run Verus formal verification on downstream verus_consumer
verus-consumer:
    cargo xtask verus-consumer

# Run Verus formal verification on verin-core and downstream verus_consumer
verus:
    cargo xtask verus

# Generate llms-full.txt bundle from README.md, skills/verin/SKILL.md, and examples/*.rs
llms-full:
    cargo xtask llms-full

# Verify llms-full.txt is up to date
llms-full-check:
    cargo xtask llms-full-check

# Verify plain_consumer and no_std_consumer (strict clippy::restriction, #![no_std], zero vstd)
plain-consumers:
    cargo xtask plain-consumers

# Verify all three downstream consumers (plain_consumer, no_std_consumer, verus_consumer)
consumers:
    cargo xtask consumers

# Supply-chain license, advisory, and source check
deny:
    cargo xtask deny

# Verify true MSRV (1.85.0) on standalone plain_consumer
msrv:
    cargo xtask msrv

# Opt-in workspace mutation testing via cargo-mutants (excluded from ci and pre-push)
[positional-arguments]
mutants *args:
    cargo xtask mutants "$@"

# Kani (CBMC) bit-precise model checking for IEEE-754 floats, Duration, and RFC 9562 UUIDs
kani:
    cargo xtask kani

# Opt-in Verus proof-mutation testing across verus_consumer and verin-core (excluded from ci and pre-push)
[positional-arguments]
verus-mutants *args:
    cargo xtask verus-mutants "$@"

# Opt-in diff-scoped per-function isolated unit + proptest coverage/mutation audit via RTI
[positional-arguments]
rti *args:
    cargo xtask rti "$@"

# Opt-in full-workspace per-function isolated unit + proptest coverage/mutation audit via RTI
[positional-arguments]
rti-all *args:
    cargo xtask rti-all "$@"

# Opt-in differential cargo-fuzz harnesses (excluded from ci and pre-push)
[positional-arguments]
fuzz target="all" seconds="15":
    cargo xtask fuzz "$1" "$2"

# Differential property tests comparing verin against skills/verin-to-rust standalone Rust
skill-diff:
    cargo xtask skill-diff

# Opt-in coverage-guided cargo-fuzz differential harness for skills/verin-to-rust
[positional-arguments]
skill-fuzz seconds="15":
    cargo xtask skill-fuzz "$1"

# Full PR verification gate
ci:
    cargo xtask ci
