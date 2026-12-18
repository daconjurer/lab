"""Turns the Rust tests' `Verifies:` tags and a `cargo test` run into LOBSTER activity files, one per crate.

A test's doc comment names what it verifies, as `/// Verifies: ika_rct_digital.reads, ika_rct_digital.writes`.
A test that passed traces to those requirements; one that failed or did not run is reported with no traces, so it
covers nothing: LOBSTER itself stores a test's status but does not use it for coverage.

Usage: `rust_tests.py <cargo-test-output> <crate-dir>=<out.lobster> ...`, run from the repository root.
"""

import json
import re
import sys
from pathlib import Path

VERIFIES = re.compile(r"^\s*///\s*Verifies:\s*(?P<ids>.+?)\s*$")
FUNCTION = re.compile(r"^\s*(?:pub\s+)?(?:async\s+)?fn\s+(?P<name>\w+)\s*\(")
RESULT = re.compile(r"^test (?:\S+::)?(?P<name>\w+) \.\.\. (?P<result>ok|FAILED|ignored)\b")
# How far below its tag a test's `fn` may be: more doc lines and attributes such as `#[tokio::test]`.
LOOKAHEAD = 12


def tagged_tests(crate: Path) -> dict[str, tuple[Path, int, list[str]]]:
    """Every test in `crate` with a `Verifies:` tag: its name, file, line and requirement IDs."""
    tests: dict[str, tuple[Path, int, list[str]]] = {}
    for source in sorted(crate.rglob("*.rs")):
        lines = source.read_text(encoding="utf-8").splitlines()
        for index, line in enumerate(lines):
            tag = VERIFIES.match(line)
            if tag is None:
                continue
            ids = [requirement.strip() for requirement in tag.group("ids").split(",")]
            for offset, below in enumerate(lines[index + 1 : index + 1 + LOOKAHEAD], start=index + 2):
                function = FUNCTION.match(below)
                if function is not None:
                    name = function.group("name")
                    if name in tests:
                        sys.exit(f"{source}:{offset}: a second tagged test named {name}")
                    tests[name] = (source, offset, ids)
                    break
            else:
                sys.exit(f"{source}:{index + 1}: a Verifies tag with no fn below it")
    return tests


def results(output: Path) -> dict[str, str]:
    """Each test's result in a `cargo test` run: ok, fail or ignored, by function name."""
    seen: dict[str, str] = {}
    for line in output.read_text(encoding="utf-8").splitlines():
        result = RESULT.match(line)
        if result is not None:
            seen[result.group("name")] = {"ok": "ok", "FAILED": "fail"}.get(result.group("result"), "not run")
    return seen


def activity(name: str, source: Path, line: int, ids: list[str], status: str) -> dict[str, object]:
    """One test as a LOBSTER activity item, tracing to its requirements only if it passed."""
    item: dict[str, object] = {
        "tag": f"rust {source.parts[1]}::{name}",
        "location": {"kind": "file", "file": str(source), "line": line, "column": None},
        "name": name,
        "messages": [],
        "just_up": [],
        "just_down": [],
        "just_global": [],
        "framework": "cargo-test",
        "kind": "test",
        "status": status,
    }
    if status == "ok":
        item["refs"] = [f"req {requirement}" for requirement in ids]
    else:
        item["messages"] = [f"test {status}: its requirements are not covered by it"]
    return item


def main() -> None:
    """Writes one activity file per crate given."""
    output, *targets = sys.argv[1:]
    run = results(Path(output))
    for target in targets:
        crate, out = target.split("=", 1)
        items = [
            activity(name, source, line, ids, run.get(name, "not run"))
            for name, (source, line, ids) in tagged_tests(Path(crate)).items()
        ]
        document = {"data": items, "generator": "lab rust_tests.py", "schema": "lobster-act-trace", "version": 3}
        Path(out).write_text(json.dumps(document, indent=2) + "\n", encoding="utf-8")
        failed = sum(item["status"] != "ok" for item in items)
        print(f"{out}: {len(items)} tests, {failed} not passing")


if __name__ == "__main__":
    main()
