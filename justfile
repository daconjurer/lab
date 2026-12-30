# One recipe per check, run the same way locally and in CI.
# Lint and format recipes fix in place by default; CI passes their flag to report and fail instead, changing nothing.

set shell := ["bash", "-euo", "pipefail", "-c"]

# Lists the recipes.
default:
    @just --list

# Every check CI runs, in CI mode: fails on any finding and changes nothing.
static: rust python site trace

# Every check, fixing what lint and format can.
check: rust-format rust-lint rust-test python-lint python-format python-types python-test requirements site trace

# The Rust checks CI runs.
rust: (rust-format "1") rust-lint rust-test

# Formats the Rust code; pass check=1 to report and fail instead (CI mode).
rust-format check="":
    cargo fmt --all {{ if check != "" { "--check" } else { "" } }}

# Each driver and each server sits behind its own Cargo feature, so a deployment builds only its own; with none, the
# drivers crate and the gateway's core must still build.
# Clippy over the workspace, then over the crates that must build with no features, then over each driver on its own, then
# over the gateway as production builds it, without `sim`.
rust-lint:
    cargo clippy --workspace --all-targets -- -D warnings
    cargo clippy -p lab-drivers --no-default-features --all-targets -- -D warnings
    cargo clippy -p lab-drivers --no-default-features --features ika-rct-digital --all-targets -- -D warnings
    cargo clippy -p lab-drivers --no-default-features --features tricontinent-c3000mp --all-targets -- -D warnings
    cargo clippy -p lab-gateway --no-default-features --all-targets -- -D warnings
    cargo clippy -p lab-gateway --no-default-features --features cell-api,ika-rct-digital --all-targets -- -D warnings

# nextest does not run doc tests, so cargo does.
# The gateway is run again as production builds it, without `sim`: it must refuse a simulator's clock and have no labsim.
# Runs the Rust tests.
rust-test:
    cargo nextest run --workspace
    cargo test --workspace --doc
    cargo nextest run -p lab-gateway --no-default-features --features cell-api,ika-rct-digital
    cargo tree -p lab-gateway --no-default-features --features cell-api,ika-rct-digital -e normal | awk '/labsim/ { print; found = 1 } END { exit found }'

# The Python checks CI runs.
python: (python-lint "false") (python-format "1") python-types python-test

# Lints the Python code; pass fix=false to report and fail instead (CI mode).
python-lint fix="true":
    uv run ruff check {{ if fix == "true" { "--fix" } else { "--no-fix" } }}

# Formats the Python code; pass check=1 to report and fail instead (CI mode).
python-format check="":
    uv run ruff format {{ if check != "" { "--check" } else { "" } }}

# Type-checks the Python code, strict.
python-types:
    uv run basedpyright

# Runs the Python tests.
python-test:
    uv run pytest

# Generates the Markdown in requirements/ from the TRLC records; pass check=1 to report and fail instead (CI mode).
requirements check="":
    uv run lab-requirements {{ if check != "" { "--check" } else { "" } }}

# Type-checks and builds the docs site, from the README, docs/ and requirements/.
[working-directory: 'site']
site:
    pnpm check
    pnpm build

# Fails on any gap the policy in traceability/lobster.yaml finds, on a failing test, or on out-of-date Markdown in
# requirements/; the report is traceability/report.html.
# Traces every requirement to passing tests and code; pass online=1 to link the report to GitHub at this commit.
[working-directory: 'traceability']
trace online="": (requirements "1")
    #!/usr/bin/env bash
    set -euo pipefail
    uv run trlc ../requirements
    # A failing test covers nothing, so the report still runs and shows what it leaves uncovered.
    tests=0
    cargo nextest run --workspace --no-fail-fast || tests=$?
    # 100 is failing tests; anything else, such as a build error, left no results to read.
    if [ "$tests" -ne 0 ] && [ "$tests" -ne 100 ]; then
        exit "$tests"
    fi
    for level in transport assumption device gateway; do
        uv run lobster-trlc --config "trlc-$level.yaml" --out "req-$level.lobster"
    done
    uv run lab-rust-trace tests ../target/nextest/default/junit.xml ../crates/lab-transport=tests-transport.lobster ../crates/lab-drivers=tests-device.lobster ../crates/lab-gateway=tests-gateway.lobster
    uv run lab-rust-trace code ../crates/lab-drivers=code-device.lobster ../crates/lab-gateway=code-gateway.lobster
    uv run lobster-report --lobster-config lobster.yaml --out report.lobster
    html=report.lobster
    if [ -n "{{ online }}" ]; then
        html=report-online.lobster
        printf '%s\n' "repo_root: .." "base_url: https://github.com/daconjurer/lab" "commit_id: '$(git rev-parse HEAD)'" > online.yaml
        # It logs an error for every file outside a submodule, which is all of them.
        uv run lobster-online-report --config online.yaml --out "$html" 2> >(grep -v "is not inside a submodule" >&2)
    fi
    uv run lab-coverage-kinds "$html"
    uv run lobster-html-report "$html" --out report.html
    uv run lobster-ci-report report.lobster
    exit "$tests"
