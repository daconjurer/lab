#!/bin/sh
# Traces requirements to passing tests and gates on the policy in lobster.yaml; run from the repository root.
set -eu
cd "$(dirname "$0")/.."
uv run trlc requirements
cargo test --workspace > traceability/cargo-test.txt 2>&1 || { cat traceability/cargo-test.txt; exit 1; }
cd traceability
for level in transport protocol device; do
  uv run lobster-trlc --config "trlc-$level.yaml" --out "req-$level.lobster"
done
uv run python rust_trace.py tests cargo-test.txt ../crates/lab-transport=tests-transport.lobster ../crates/lab-drivers=tests-device.lobster
uv run python rust_trace.py code ../crates/lab-drivers=code-device.lobster
uv run lobster-report --lobster-config lobster.yaml --out report.lobster
uv run lobster-html-report report.lobster --out report.html
uv run lobster-ci-report report.lobster
