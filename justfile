# One recipe per check, run the same way locally and in CI.
# Lint and format recipes fix in place by default; CI passes their flag to report and fail instead, changing nothing.

set shell := ["bash", "-euo", "pipefail", "-c"]

# Lists the recipes.
default:
    @just --list

# Every check CI runs, in CI mode: fails on any finding and changes nothing.
static: rust python site trace

# Every check, fixing what lint and format can.
check: rust-format rust-lint rust-test python-lint python-format python-types site trace

# The Rust checks CI runs.
rust: (rust-format "1") rust-lint rust-test

# Formats the Rust code; pass check=1 to report and fail instead (CI mode).
rust-format check="":
    cargo fmt --all {{ if check != "" { "--check" } else { "" } }}

# Each driver and each server sits behind its own Cargo feature, so a deployment builds only its own; with none, the
# drivers crate and the gateway's core must still build.
# Clippy over the workspace, then over the crates that must build with no features.
rust-lint:
    cargo clippy --workspace --all-targets -- -D warnings
    cargo clippy -p lab-drivers --no-default-features --all-targets -- -D warnings
    cargo clippy -p lab-gateway --no-default-features --all-targets -- -D warnings

# Runs the Rust tests.
rust-test:
    cargo test --workspace

# The Python checks CI runs.
python: (python-lint "false") (python-format "1") python-types

# Lints the Python code; pass fix=false to report and fail instead (CI mode).
python-lint fix="true":
    uv run ruff check {{ if fix == "true" { "--fix" } else { "--no-fix" } }}

# Formats the Python code; pass check=1 to report and fail instead (CI mode).
python-format check="":
    uv run ruff format {{ if check != "" { "--check" } else { "" } }}

# Type-checks the Python code, strict.
python-types:
    uv run basedpyright

# Type-checks and builds the docs site, from the README and docs/.
[working-directory: 'site']
site:
    pnpm check
    pnpm build

# Fails on any gap the policy in traceability/lobster.yaml finds, or on a failing test; the report is
# traceability/report.html.
# Traces every requirement to passing tests and code.
[working-directory: 'traceability']
trace:
    #!/usr/bin/env bash
    set -euo pipefail
    uv run trlc ../requirements
    # A failing test covers nothing, so the report still runs and shows what it leaves uncovered.
    tests=0
    cargo test --workspace > cargo-test.txt 2>&1 || tests=$?
    for level in transport protocol device; do
        uv run lobster-trlc --config "trlc-$level.yaml" --out "req-$level.lobster"
    done
    uv run python rust_trace.py tests cargo-test.txt ../crates/lab-transport=tests-transport.lobster ../crates/lab-drivers=tests-device.lobster
    uv run python rust_trace.py code ../crates/lab-drivers=code-device.lobster
    uv run lobster-report --lobster-config lobster.yaml --out report.lobster
    uv run lobster-html-report report.lobster --out report.html
    uv run lobster-ci-report report.lobster
    if [ "$tests" -ne 0 ]; then
        grep -E '^test .* FAILED$|^failures:$' cargo-test.txt || true
        echo "cargo test failed (exit $tests); its output is traceability/cargo-test.txt" >&2
        exit "$tests"
    fi
