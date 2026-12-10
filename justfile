set shell := ["bash", "--noprofile", "--norc", "-o", "errexit", "-o", "errtrace", "-o", "nounset", "-o", "pipefail", "-c"]

default:
    just --list

# Fast type-check across workspace
check:
    cargo check --all-features --all-targets --workspace

# Format check
fmt-check:
    cargo fmt --all -- --check

# Clippy lint gate across workspace
lint:
    cargo clippy --all-features --all-targets --workspace -- --deny warnings
    cargo clippy --all-targets --no-default-features --workspace -- --deny warnings

# Run unit, integration, and doc tests across all-features and minimal features
test:
    cargo test --all-features --workspace
    cargo test --no-default-features --workspace -- --skip compile_fail_guards

# Build and execute every registered example under minimal required-features and all-features
examples:
    #!/usr/bin/env -S bash --noprofile --norc -o errexit -o errtrace -o nounset -o pipefail
    example_rows="$(awk '
        /^\[\[example\]\]/ { if (name != "") printf "%s\t%s\n", name, req; name = ""; req = ""; in_ex = 1; next }
        /^\[/ && !/^\[\[example\]\]/ { if (name != "") printf "%s\t%s\n", name, req; name = ""; req = ""; in_ex = 0; next }
        in_ex && /^name =/ { gsub(/"/, "", $3); name = $3 }
        in_ex && /^required-features =/ {
            line = $0
            sub(/^[^[]*\[/, "", line)
            sub(/\].*$/, "", line)
            gsub(/[" ]/, "", line)
            req = line
        }
        END { if (name != "") printf "%s\t%s\n", name, req }
    ' Cargo.toml)"
    while IFS=$'\t' read -r ex req; do
        if [[ -n ${ex} ]]; then
            if [[ -n ${req} ]]; then
                printf 'Running example (minimal features %s): %s\n' "${req}" "${ex}"
                cargo run --example "${ex}" --features "${req}" --no-default-features --quiet
            else
                printf 'Running example (no-default-features): %s\n' "${ex}"
                cargo run --example "${ex}" --no-default-features --quiet
            fi
            printf 'Running example (all-features): %s\n' "${ex}"
            cargo run --all-features --example "${ex}" --quiet
        fi
    done <<< "${example_rows}"

# Check markdown documentation formatting
docs:
    #!/usr/bin/env -S bash --noprofile --norc -o errexit -o errtrace -o nounset -o pipefail
    md_list="$(git ls-files '*.md')"
    files=()
    while IFS= read -r file; do
        if [[ -n ${file} ]]; then
            files+=("${file}")
        fi
    done <<< "${md_list}"
    mado check "${files[@]}" < /dev/null

# Verify rustdoc builds cleanly without warnings
doc-build:
    RUSTDOCFLAGS="--deny warnings" cargo doc --all-features --no-deps --workspace

# Run AST hygiene & invariant checks
verify:
    rust-script scripts/verify.rs

# Run strictest shellcheck + shfmt + shebang parity checks across justfile and scripts/
shell-lint:
    rust-script scripts/check_shell.rs

# Enforce 100.00% 4-axis coverage (regions, functions, lines, branches)
coverage:
    scripts/check-coverage

# Run Verus formal verification on verin-core
verus-core:
    #!/usr/bin/env -S bash --noprofile --norc -o errexit -o errtrace -o nounset -o pipefail
    if [[ -d "${PWD}/.tools/verus-arm64-macos" ]]; then
        export PATH="${PWD}/.tools/verus-arm64-macos:${PATH}"
        export VERUS_Z3_PATH="${VERUS_Z3_PATH:-${PWD}/.tools/verus-arm64-macos/z3}"
    elif [[ -d "${PWD}/.tools/verus-x86-linux" ]]; then
        export PATH="${PWD}/.tools/verus-x86-linux:${PATH}"
        export VERUS_Z3_PATH="${VERUS_Z3_PATH:-${PWD}/.tools/verus-x86-linux/z3}"
    fi
    if ! out_core="$(cargo-verus verify --features verus --no-default-features --package verin-core 2>&1)"; then
        printf '%s\n' "${out_core}"
        exit 1
    fi
    printf '%s\n' "${out_core}"
    if grep --quiet "automatically chose triggers" <<< "${out_core}"; then
        printf '%s\n' "ERROR: verin-core emitted auto-chosen trigger notes" >&2
        exit 1
    fi
    if ! out_all="$(cargo-verus verify --all-features --package verin-core 2>&1)"; then
        printf '%s\n' "${out_all}"
        exit 1
    fi
    printf '%s\n' "${out_all}"
    if grep --quiet "automatically chose triggers" <<< "${out_all}"; then
        printf '%s\n' "ERROR: verin-core (--all-features) emitted auto-chosen trigger notes" >&2
        exit 1
    fi

# Run Verus formal verification on downstream verus_consumer
verus-consumer:
    #!/usr/bin/env -S bash --noprofile --norc -o errexit -o errtrace -o nounset -o pipefail
    if [[ -d "${PWD}/.tools/verus-arm64-macos" ]]; then
        export PATH="${PWD}/.tools/verus-arm64-macos:${PATH}"
        export VERUS_Z3_PATH="${VERUS_Z3_PATH:-${PWD}/.tools/verus-arm64-macos/z3}"
    elif [[ -d "${PWD}/.tools/verus-x86-linux" ]]; then
        export PATH="${PWD}/.tools/verus-x86-linux:${PATH}"
        export VERUS_Z3_PATH="${VERUS_Z3_PATH:-${PWD}/.tools/verus-x86-linux/z3}"
    fi
    if ! out_consumer="$(cargo-verus verify --manifest-path tests/verus_consumer/Cargo.toml 2>&1)"; then
        printf '%s\n' "${out_consumer}"
        exit 1
    fi
    printf '%s\n' "${out_consumer}"
    if grep --quiet "automatically chose triggers" <<< "${out_consumer}"; then
        printf '%s\n' "ERROR: verus_consumer emitted auto-chosen trigger notes" >&2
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
    #!/usr/bin/env -S bash --noprofile --norc -o errexit -o errtrace -o nounset -o pipefail
    cargo clippy --lib --manifest-path tests/plain_consumer/Cargo.toml -- --deny warnings
    RUSTDOCFLAGS="--deny warnings" cargo doc --document-private-items --manifest-path tests/plain_consumer/Cargo.toml --no-deps
    cargo test --manifest-path tests/plain_consumer/Cargo.toml
    plain_tree="$(cargo tree --manifest-path tests/plain_consumer/Cargo.toml)"
    if grep --quiet "vstd" <<< "${plain_tree}"; then
        printf '%s\n' "ERROR: plain_consumer pulled vstd into its dependency tree" >&2
        exit 1
    fi
    cargo clippy --lib --manifest-path tests/no_std_consumer/Cargo.toml -- --deny warnings
    RUSTDOCFLAGS="--deny warnings" cargo doc --manifest-path tests/no_std_consumer/Cargo.toml --no-deps
    cargo test --manifest-path tests/no_std_consumer/Cargo.toml
    no_std_tree="$(cargo tree --manifest-path tests/no_std_consumer/Cargo.toml)"
    if grep --quiet "vstd" <<< "${no_std_tree}"; then
        printf '%s\n' "ERROR: no_std_consumer pulled vstd into its dependency tree" >&2
        exit 1
    fi
    cargo check --lib --manifest-path tests/verus_consumer/Cargo.toml
    printf '%s\n' "consumers: passed plain_consumer (strict clippy::restriction), no_std_consumer (#![no_std]), verus_consumer (dual-mode plain cargo), rustdoc, tests, and 0 vstd dependencies"

# Supply-chain license, advisory, and source check
deny:
    cargo deny check

# Verify true MSRV (1.85.0) on standalone plain_consumer
msrv:
    RUSTUP_TOOLCHAIN=1.85.0 cargo test --manifest-path tests/plain_consumer/Cargo.toml

# Opt-in mutation testing over verin-core (excluded from ci and pre-push)
[positional-arguments]
mutants *args:
    #!/usr/bin/env -S bash --noprofile --norc -o errexit -o errtrace -o nounset -o pipefail
    mutants_tmp="${PWD}/target/mutants-tmp"
    mkdir -p "${mutants_tmp}"
    cleanup() {
        rm -rf -- "${mutants_tmp}"
    }
    trap cleanup EXIT INT TERM
    env -u CARGO_TARGET_DIR TMPDIR="${mutants_tmp}" cargo mutants --jobs 2 --workspace "$@"

# Kani (CBMC) bit-precise model checking for IEEE-754 floats, Duration & RFC 9562 UUIDs (also runs in CI)
kani:
    cargo kani --features uuid --no-default-features --package verin-core

# Opt-in Verus proof-mutation testing across verus_consumer and verin-core (excluded from ci and pre-push)
[positional-arguments]
verus-mutants *args:
    #!/usr/bin/env -S bash --noprofile --norc -o errexit -o errtrace -o nounset -o pipefail
    if [[ -d "${PWD}/.tools/verus-arm64-macos" ]]; then
        export PATH="${PWD}/.tools/verus-arm64-macos:${PATH}"
        export VERUS_Z3_PATH="${VERUS_Z3_PATH:-${PWD}/.tools/verus-arm64-macos/z3}"
    elif [[ -d "${PWD}/.tools/verus-x86-linux" ]]; then
        export PATH="${PWD}/.tools/verus-x86-linux:${PATH}"
        export VERUS_Z3_PATH="${VERUS_Z3_PATH:-${PWD}/.tools/verus-x86-linux/z3}"
    fi
    VM_BIN="${VERUS_MUTANTS_BIN:-cargo-verus-mutants}"
    (cd tests/verus_consumer && "${VM_BIN}" run --automatic-only --in-place)
    "${VM_BIN}" run --config .verus-mutants.toml --operator dead-refusal --operator drop-requires --redundancy "$@"

# Opt-in diff-scoped per-function isolated unit + proptest coverage/mutation audit via RTI
[positional-arguments]
rti *args:
    #!/usr/bin/env -S bash --noprofile --norc -o errexit -o errtrace -o nounset -o pipefail
    RTI_BIN="${RTI_BIN:-rti}"
    exec "${RTI_BIN}" --coverage "$@"

# Opt-in full-workspace per-function isolated unit + proptest coverage/mutation audit via RTI
[positional-arguments]
rti-all *args:
    #!/usr/bin/env -S bash --noprofile --norc -o errexit -o errtrace -o nounset -o pipefail
    RTI_BIN="${RTI_BIN:-rti}"
    exec "${RTI_BIN}" --all-functions --coverage "$@"

# Opt-in differential cargo-fuzz harnesses (excluded from ci and pre-push)
[positional-arguments]
fuzz target="all" seconds="15":
    #!/usr/bin/env -S bash --noprofile --norc -o errexit -o errtrace -o nounset -o pipefail
    target="$1"
    seconds="$2"
    export RUSTUP_TOOLCHAIN="nightly-2026-12-09"
    run_one() {
        cargo fuzz run "$1" -- -max_total_time="${seconds}" -rss_limit_mb=4096
    }
    if [[ ${target} == "all" ]]; then
        run_one fuzz_serde_streaming
        run_one fuzz_schema_oracle
        run_one fuzz_path_and_url
        run_one fuzz_macros_no_panic
    else
        run_one "${target}"
    fi

# Differential property tests comparing verin against skills/verin-to-rust standalone Rust
skill-diff:
    cargo clippy --all-targets --manifest-path skills/verin-to-rust/tests/Cargo.toml -- --deny warnings
    cargo test --manifest-path skills/verin-to-rust/tests/Cargo.toml

# Opt-in coverage-guided cargo-fuzz differential harness for skills/verin-to-rust
[positional-arguments]
skill-fuzz seconds="15":
    #!/usr/bin/env -S bash --noprofile --norc -o errexit -o errtrace -o nounset -o pipefail
    seconds="$1"
    export RUSTUP_TOOLCHAIN="nightly-2026-12-09"
    (cd skills/verin-to-rust/tests && cargo fuzz run fuzz-verin-to-rust -- -max_total_time="${seconds}" -rss_limit_mb=4096)

# Full PR verification gate
ci: fmt-check lint verify shell-lint test examples doc-build docs llms-full-check
