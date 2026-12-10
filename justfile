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

# Enforce 100.00% 4-axis coverage (regions, functions, lines, branches)
coverage:
    scripts/check-coverage

# Run Verus formal verification on verin-core
verus-core:
    #!/usr/bin/env bash
    set -euo pipefail
    if [[ -d "$PWD/.tools/verus-arm64-macos" ]]; then
        export PATH="$PWD/.tools/verus-arm64-macos:$PATH"
        export VERUS_Z3_PATH="${VERUS_Z3_PATH:-$PWD/.tools/verus-arm64-macos/z3}"
    elif [[ -d "$PWD/.tools/verus-x86-linux" ]]; then
        export PATH="$PWD/.tools/verus-x86-linux:$PATH"
        export VERUS_Z3_PATH="${VERUS_Z3_PATH:-$PWD/.tools/verus-x86-linux/z3}"
    fi
    if ! out_core=$(cargo-verus verify -p verin-core --no-default-features --features verus 2>&1); then
        echo "$out_core"
        exit 1
    fi
    echo "$out_core"
    if grep -q "automatically chose triggers" <<<"$out_core"; then
        echo "ERROR: verin-core emitted auto-chosen trigger notes" >&2
        exit 1
    fi

# Run Verus formal verification on downstream verus_consumer
verus-consumer:
    #!/usr/bin/env bash
    set -euo pipefail
    if [[ -d "$PWD/.tools/verus-arm64-macos" ]]; then
        export PATH="$PWD/.tools/verus-arm64-macos:$PATH"
        export VERUS_Z3_PATH="${VERUS_Z3_PATH:-$PWD/.tools/verus-arm64-macos/z3}"
    elif [[ -d "$PWD/.tools/verus-x86-linux" ]]; then
        export PATH="$PWD/.tools/verus-x86-linux:$PATH"
        export VERUS_Z3_PATH="${VERUS_Z3_PATH:-$PWD/.tools/verus-x86-linux/z3}"
    fi
    if ! out_consumer=$(cargo-verus verify --manifest-path tests/verus_consumer/Cargo.toml 2>&1); then
        echo "$out_consumer"
        exit 1
    fi
    echo "$out_consumer"
    if grep -q "automatically chose triggers" <<<"$out_consumer"; then
        echo "ERROR: verus_consumer emitted auto-chosen trigger notes" >&2
        exit 1
    fi

# Run Verus formal verification on verin-core and downstream verus_consumer
verus: verus-core verus-consumer

# Generate llms-full.txt bundle from README.md, skills/verin/SKILL.md, and examples/*.rs
llms-full:
    rust-script scripts/gen_llms_full.rs

# Verify llms-full.txt is up to date
llms-full-check:
    rust-script scripts/gen_llms_full.rs --check

# Verify twin downstream consumers (plain Rust with strict restriction lints + #![no_std] + zero vstd + Verus consumer)
consumers: verus
    #!/usr/bin/env bash
    set -euo pipefail
    cargo clippy --manifest-path tests/plain_consumer/Cargo.toml --lib -- -D warnings
    RUSTDOCFLAGS="-D warnings" cargo doc --manifest-path tests/plain_consumer/Cargo.toml --no-deps --document-private-items
    cargo test --manifest-path tests/plain_consumer/Cargo.toml
    if cargo tree --manifest-path tests/plain_consumer/Cargo.toml | grep -q "vstd"; then
        echo "ERROR: plain_consumer pulled vstd into its dependency tree" >&2
        exit 1
    fi
    cargo clippy --manifest-path tests/no_std_consumer/Cargo.toml --lib -- -D warnings
    RUSTDOCFLAGS="-D warnings" cargo doc --manifest-path tests/no_std_consumer/Cargo.toml --no-deps
    cargo test --manifest-path tests/no_std_consumer/Cargo.toml
    if cargo tree --manifest-path tests/no_std_consumer/Cargo.toml | grep -q "vstd"; then
        echo "ERROR: no_std_consumer pulled vstd into its dependency tree" >&2
        exit 1
    fi
    echo "consumers: passed plain_consumer (strict clippy::restriction), no_std_consumer (#![no_std]), rustdoc, tests, and 0 vstd dependencies"

# Supply-chain license, advisory, and source check
deny:
    cargo deny check

# Verify true MSRV (1.85.0) on standalone plain_consumer
msrv:
    RUSTUP_TOOLCHAIN=1.85.0 cargo test --manifest-path tests/plain_consumer/Cargo.toml

# Opt-in mutation testing over verin-core (excluded from ci and pre-push)
[positional-arguments]
mutants *args:
    #!/usr/bin/env bash
    set -euo pipefail
    MUTANTS_TMP="$PWD/target/mutants-tmp"
    mkdir -p "$MUTANTS_TMP"
    exec env -u CARGO_TARGET_DIR TMPDIR="$MUTANTS_TMP" cargo mutants --workspace -j 2 "$@"

# Opt-in Kani (CBMC) bit-precise model checking for IEEE-754 floats & Duration (excluded from ci and pre-push)
kani:
    cargo kani -p verin-core --no-default-features

# Opt-in Verus proof-mutation testing across verus_consumer and verin-core (excluded from ci and pre-push)
[positional-arguments]
verus-mutants *args:
    #!/usr/bin/env bash
    set -euo pipefail
    if [[ -d "$PWD/.tools/verus-arm64-macos" ]]; then
        export PATH="$PWD/.tools/verus-arm64-macos:$PATH"
        export VERUS_Z3_PATH="${VERUS_Z3_PATH:-$PWD/.tools/verus-arm64-macos/z3}"
    elif [[ -d "$PWD/.tools/verus-x86-linux" ]]; then
        export PATH="$PWD/.tools/verus-x86-linux:$PATH"
        export VERUS_Z3_PATH="${VERUS_Z3_PATH:-$PWD/.tools/verus-x86-linux/z3}"
    fi
    VM_BIN="${VERUS_MUTANTS_BIN:-cargo-verus-mutants}"
    (cd tests/verus_consumer && "$VM_BIN" run --in-place --automatic-only)
    "$VM_BIN" run --config .verus-mutants.toml --redundancy --operator drop-requires --operator dead-refusal "$@"

# Opt-in per-function isolated unit + proptest coverage/mutation audit via RTI (excluded from ci and pre-push)
[positional-arguments]
rti *args:
    #!/usr/bin/env bash
    set -euo pipefail
    RTI_BIN="${RTI_BIN:-rti}"
    exec "$RTI_BIN" --all-functions --coverage "$@"

# Opt-in differential cargo-fuzz harnesses (excluded from ci and pre-push)
fuzz target="all" seconds="15":
    #!/usr/bin/env bash
    set -euo pipefail
    export RUSTUP_TOOLCHAIN="nightly-2026-09-03"
    run_one() {
        cargo fuzz run "$1" -- -max_total_time="{{seconds}}" -rss_limit_mb=4096
    }
    if [[ "{{target}}" == "all" ]]; then
        run_one fuzz_serde_streaming
        run_one fuzz_schema_oracle
        run_one fuzz_path_and_url
        run_one fuzz_macros_no_panic
    else
        run_one "{{target}}"
    fi

# Differential property tests comparing verin against skills/verin-to-rust standalone Rust
skill-diff:
    cargo clippy --manifest-path skills/verin-to-rust/tests/Cargo.toml --all-targets -- -D warnings
    cargo test --manifest-path skills/verin-to-rust/tests/Cargo.toml

# Opt-in coverage-guided cargo-fuzz differential harness for skills/verin-to-rust
skill-fuzz seconds="15":
    #!/usr/bin/env bash
    set -euo pipefail
    export RUSTUP_TOOLCHAIN="nightly-2026-09-03"
    (cd skills/verin-to-rust/tests && cargo fuzz run fuzz-verin-to-rust -- -max_total_time="{{seconds}}" -rss_limit_mb=4096)

# Full PR verification gate
ci: fmt-check lint verify test examples doc-build docs llms-full-check
