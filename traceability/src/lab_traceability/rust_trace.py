"""Turns the Rust code's tracing tags into LOBSTER files, one per crate.

A test's doc comment names what it verifies, as `/// Verifies: ika_rct_digital.reads, ika_rct_digital.writes`.
A test that passed traces to those requirements; one that failed or did not run is reported with no traces, so it
covers nothing: LOBSTER itself stores a test's status but does not use it for coverage.
Only integration tests, in a crate's `tests/`, are evidence: a `Verifies:` tag on a unit test in `src/` is refused,
since requirements are verified where the crate is used, not inside it.

A function names what it implements in a plain comment, kept out of its docs, as
`// Implements: ika_rct_digital.temperature_held`.
Only tagged functions are reported, each by its module path, and a method by its type and trait too, so that a device's
client and its driver can both have one of the same name.

Usage:
- `lab-rust-trace tests <nextest-junit.xml> <crate-dir>=<out.lobster> ...`
- `lab-rust-trace code <crate-dir>=<out.lobster> ...`
"""

import json
import re
import sys
from pathlib import Path
from typing import Protocol
from xml.etree import ElementTree as ET

VERIFIES = re.compile(r"^\s*///\s*Verifies:\s*(?P<ids>.+?)\s*$")
IMPLEMENTS = re.compile(r"^\s*//\s*Implements:\s*(?P<ids>.+?)\s*$")
FUNCTION = re.compile(r"^\s*(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?fn\s+(?P<name>\w+)\s*[(<]")
# How far below its tag a function's `fn` may be: more doc lines and attributes such as `#[tokio::test]`.
LOOKAHEAD = 12

Tagged = dict[str, tuple[Path, int, list[str]]]


class TracedName(Protocol):
    """How a tagged function is named in the trace."""

    def __call__(self, crate: Path, source: Path, owner: str, function: str, /) -> str:
        """The name of `function`, a method of `owner` or free if that is empty, in the file `source` of `crate`."""
        ...


def tagged(crate: Path, tag: re.Pattern[str], name: TracedName) -> Tagged:
    """Every function in `crate` under a `tag`: its traced name, file, line and requirement IDs."""
    found: Tagged = {}
    for source in sorted(crate.rglob("*.rs")):
        lines = source.read_text(encoding="utf-8").splitlines()
        for index, line in enumerate(lines):
            match = tag.match(line)
            if match is None:
                continue
            ids = [requirement.strip() for requirement in match.group("ids").split(",")]
            for offset, below in enumerate(lines[index + 1 : index + 1 + LOOKAHEAD], start=index + 2):
                function = FUNCTION.match(below)
                if function is not None:
                    traced = name(crate, source, owner(lines, offset - 1), function.group("name"))
                    if traced in found:
                        sys.exit(f"{source}:{offset}: a second tagged function traced as {traced}")
                    found[traced] = (source, offset, ids)
                    break
            else:
                sys.exit(f"{source}:{index + 1}: a tag with no fn below it")
    return found


def after_generics(text: str) -> str:
    """`text` without the generics it starts with, if any."""
    depth = 0
    for index, character in enumerate(text):
        depth += {"<": 1, ">": -1}.get(character, 0)
        if depth == 0:
            return text[index + 1 :] if character == ">" else text
    return text


def owner(lines: list[str], function: int) -> str:
    """What the function at index `function` is a method of, empty for a free function.

    As `C3000mpDriver`, or with the trait it implements, as `C3000mpDriver::Stateful<VolumeControlState>`: one type may
    implement a trait several times.
    It relies on rustfmt, which starts a top-level `impl` and its closing brace at the start of a line.
    """
    if not lines[function].startswith(" "):
        return ""
    start = next((i for i in range(function, -1, -1) if re.match(r"(?!where\b)\w|}", lines[i])), None)
    if start is None or not re.match(r"impl\b", lines[start]):
        return ""
    header = " ".join(line.strip() for line in lines[start:function]).split("{", 1)[0]
    header = after_generics(header.removeprefix("impl").strip())
    header = re.split(r"\bwhere\b", header)[0].strip()
    trait, found, of = header.rpartition(" for ")
    of = of.split("<", 1)[0].strip()
    return f"{of}::{trait.replace(' ', '')}" if found else of


def by_crate(crate: Path, _source: Path, _owner: str, function: str) -> str:
    """A test by its crate and function name, as `lab-drivers::a_reply_within_the_timeout_is_read`."""
    return f"{crate.name}::{function}"


def code_name(crate: Path, source: Path, of: str, function: str) -> str:
    """A function by its module path, as `lab-drivers::ika::rct_digital::held`, and what it is a method of."""
    modules = [
        module for module in source.relative_to(crate / "src").with_suffix("").parts if module not in ("lib", "mod")
    ]
    return "::".join([crate.name, *modules, *([of] if of else []), function])


def results(junit: Path) -> dict[tuple[str, str], str]:
    """Each test's result in a `cargo-nextest` run, ok or fail, by test binary and function name.

    nextest names an integration test's binary `<crate>::<file>`, and leaves ignored tests out.
    """
    seen: dict[tuple[str, str], str] = {}
    for suite in ET.parse(junit).getroot().iter("testsuite"):  # noqa: S314 - written by our own nextest run
        for case in suite.iter("testcase"):
            failed = case.find("failure") is not None or case.find("error") is not None
            function = case.attrib["name"].rsplit("::", 1)[-1]
            seen[suite.attrib["name"], function] = "fail" if failed else "ok"
    return seen


def item(tag: str, name: str, source: Path, line: int) -> dict[str, object]:
    """The fields every LOBSTER item has."""
    return {
        "tag": f"rust {tag}",
        "location": {"kind": "file", "file": str(source), "line": line, "column": None},
        "name": name,
        "messages": [],
        "just_up": [],
        "just_down": [],
        "just_global": [],
        "refs": [],
    }


def activity(traced: str, source: Path, line: int, ids: list[str], status: str) -> dict[str, object]:
    """One test as a LOBSTER activity item, tracing to its requirements only if it passed."""
    test = item(traced, traced.rsplit("::", 1)[-1], source, line) | {
        "framework": "cargo-nextest",
        "kind": "test",
        "status": status,
    }
    if status == "ok":
        test["refs"] = [f"req {requirement}" for requirement in ids]
    else:
        test["messages"] = [f"test {status}: its requirements are not covered by it"]
    return test


def implementation(name: str, source: Path, line: int, ids: list[str]) -> dict[str, object]:
    """One function as a LOBSTER implementation item."""
    return item(name, name, source, line) | {
        "language": "Rust",
        "kind": "function",
        "refs": [f"req {requirement}" for requirement in ids],
    }


def write(out: str, schema: str, items: list[dict[str, object]]) -> None:
    """Writes one LOBSTER file."""
    document = {"data": items, "generator": "lab-rust-trace", "schema": schema, "version": 3}
    Path(out).write_text(json.dumps(document, indent=2) + "\n", encoding="utf-8")


def main() -> None:
    """Writes one file per crate given."""
    match sys.argv[1:]:
        case ["tests", output, *targets]:
            run = results(Path(output))
            for target in targets:
                crate, out = target.split("=", 1)
                tests = tagged(Path(crate), VERIFIES, by_crate)
                for source, line, _ in tests.values():
                    if source.relative_to(crate).parts[0] != "tests":
                        sys.exit(f"{source}:{line}: a Verifies tag outside tests/, where only integration tests go")
                items = [
                    activity(
                        traced,
                        source,
                        line,
                        ids,
                        run.get((f"{Path(crate).name}::{source.stem}", traced.rsplit("::", 1)[-1]), "not run"),
                    )
                    for traced, (source, line, ids) in tests.items()
                ]
                write(out, "lobster-act-trace", items)
                failed = sum(item["status"] != "ok" for item in items)
                print(f"{out}: {len(items)} tests, {failed} not passing")
        case ["code", *targets]:
            for target in targets:
                crate, out = target.split("=", 1)
                items = [
                    implementation(name, source, line, ids)
                    for name, (source, line, ids) in tagged(Path(crate), IMPLEMENTS, code_name).items()
                ]
                write(out, "lobster-imp-trace", items)
                print(f"{out}: {len(items)} functions")
        case _:
            sys.exit(__doc__)


if __name__ == "__main__":
    main()
