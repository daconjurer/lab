"""Generates the Markdown in `requirements/` from the TRLC records, one file beside each `.trlc` file.

The records are the only source: "Refines" links come from their references, and "Verified by" from the `Verifies:`
tags on the Rust tests.

Usage, run from the repository root:
- `lab-requirements` writes the files.
- `lab-requirements --check` fails if any file is out of date, and changes nothing.
"""

# TRLC ships no types, so its objects are Any here.
# pyright: reportMissingTypeStubs=false

import os
import re
import sys
from collections import defaultdict
from pathlib import Path
from typing import Any, cast

from trlc.errors import Message_Handler
from trlc.trlc import Source_Manager

from lab_traceability.rust_trace import VERIFIES, by_crate, tagged

# The repository root: commands run from it.
ROOT = Path.cwd()
REQUIREMENTS = ROOT / "requirements"

LABELS = {
    "Liveness": "Liveness/Procedural",
    "Event_Driven": "Event-driven",
    "State_Driven": "State-driven",
    "Environment": "about the device or its protocol",
    "Use": "of use, on whoever calls the driver",
}
# The fields that hold text, with their names in the Markdown, in order.
TEXTS = {
    "statement": "Requirement",
    "invariant": "Invariant",
    "ongoing": "Ongoing condition",
    "eventually": "Eventually",
    "sli": "SLI",
    "target": "Target",
    "environment": "Environment",
    "standalone": "Stands alone",
}

Fields = dict[str, Any]


def read_records() -> dict[Path, dict[str, Fields]]:
    """Every record's fields by its full name, under the Markdown file it goes to."""
    manager: Any = Source_Manager(Message_Handler())
    _ = manager.register_directory(str(REQUIREMENTS))
    symbols: Any = manager.process()
    if symbols is None:
        sys.exit("the TRLC records have errors")
    files: dict[Path, dict[str, Fields]] = defaultdict(dict)
    records: list[Any] = list(symbols.iter_record_objects())
    for record in sorted(records, key=lambda record: int(record.location.line_no)):
        source = Path(record.location.file_name).resolve()
        page = source.with_name(source.stem.replace("_", "-") + ".md")
        files[page][record.fully_qualified_name()] = record.to_python_dict()
    return files


def verifying_tests() -> dict[str, dict[str, list[str]]]:
    """The tests tagged with each requirement, by test file."""
    tests: dict[str, dict[str, list[str]]] = defaultdict(lambda: defaultdict(list))
    for crate in sorted((ROOT / "crates").iterdir()):
        for name, (source, _, ids) in tagged(crate, VERIFIES, by_crate).items():
            for requirement in ids:
                tests[requirement][source.relative_to(ROOT).as_posix()].append(name.rsplit("::", 1)[-1])
    return tests


def label(value: str | None) -> str:
    """An enumeration value as text."""
    return "none" if value is None else LABELS.get(value, value.replace("_", " ").capitalize())


def text(value: str, indent: str = "") -> str:
    """A record's text, with its own line breaks and the Markdown's indentation."""
    return "\n".join((indent + line.strip()).rstrip() for line in value.strip().splitlines()).removeprefix(indent)


class Pages:
    """Renders the records as Markdown pages that link to each other."""

    def __init__(self) -> None:
        """Reads the records and the tests' tags."""
        self.files: dict[Path, dict[str, Fields]] = read_records()
        self.tests: dict[str, dict[str, list[str]]] = verifying_tests()
        self.page_of: dict[str, Path] = {name: page for page, records in self.files.items() for name in records}
        self.refined_by: dict[str, list[str]] = defaultdict(list)
        self.relied_on_by: dict[str, list[str]] = defaultdict(list)
        for records in self.files.values():
            for name, fields in records.items():
                for refined in cast("list[str]", fields.get("refines") or []):
                    self.refined_by[refined].append(name)
                for assumed in cast("list[str]", fields.get("relies_on") or []):
                    self.relied_on_by[assumed].append(name)

    def links(self, names: list[str], page: Path) -> str:
        """Links from `page` to the requirements named."""

        def link(name: str) -> str:
            target = self.page_of[name]
            path = "" if target == page else os.path.relpath(target, page.parent)
            return f"[`{name}`]({path}#{name})"

        return ", ".join(map(link, names))

    def prose(self, value: str, page: Path) -> str:
        """A field's text, with each requirement it names in backticks linked."""
        return re.sub(
            r"`([\w.]+)`",
            lambda name: self.links([name[1]], page) if name[1] in self.page_of else name[0],
            text(value, "  "),
        )

    def evidence(self, name: str, fields: Fields, page: Path) -> str:
        """What verifies a requirement: its tests, the requirements that refine it, or a review."""
        if fields["review"]:
            return f"review: {self.prose(fields['review'], page)}"
        if name in self.tests:
            return "; ".join(
                f"{', '.join(f'`{test}`' for test in tests)} in `{source}`"
                for source, tests in self.tests[name].items()
            )
        if name in self.refined_by:
            return f"the requirements that refine it: {self.links(self.refined_by[name], page)}"
        return "nothing yet"

    def requirement(self, name: str, fields: Fields, page: Path) -> str:
        """One requirement or assumption: its anchor, its heading and a line per field."""
        if "kind" in fields:
            lines = [
                f"**Kind:** assumption {label(fields['kind'])}.",
                f"**Assumption:** {self.prose(fields['statement'], page).removesuffix('.')}.",
            ]
            if name in self.relied_on_by:
                lines.append(f"**Relied on by:** {self.links(self.relied_on_by[name], page)}.")
        else:
            lines = [f"**Shape:** {label(fields['shape'])}.", f"**EARS pattern:** {label(fields['ears'])}."]
            if fields["category"]:
                lines += [
                    f"**Category:** {label(fields['category'])}.",
                    f"**Verification tier:** {label(fields['tier'])}.",
                ]
            for key, title in TEXTS.items():
                if fields.get(key):
                    lines.append(f"**{title}:** {self.prose(fields[key], page).removesuffix('.')}.")
            for key, title in (("refines", "Refines"), ("relies_on", "Relies on")):
                if fields.get(key):
                    lines.append(f"**{title}:** {self.links(fields[key], page)}.")
        lines.append(f"**Verified by:** {self.evidence(name, fields, page).removesuffix('.')}.")
        body = "\n".join(f"- {line}" for line in lines)
        return f'<a id="{name}"></a>\n## {name}: {fields["title"]}\n\n{body}\n'

    def render(self) -> dict[Path, str]:
        """Every generated file's text."""
        pages: dict[Path, str] = {}
        for page, records in self.files.items():
            source = page.stem.replace("-", "_") + ".trlc"
            documents = [fields for fields in records.values() if "intro" in fields]
            if len(documents) != 1:
                sys.exit(f"{page.with_name(source)}: needs one Document record, has {len(documents)}")
            head = (
                f"<!-- Generated from {source} by `just requirements`; do not edit. -->\n\n"
                f"# {documents[0]['title']}\n\n{text(documents[0]['intro'])}\n"
            )
            requirements = [
                self.requirement(name, fields, page) for name, fields in records.items() if "intro" not in fields
            ]
            pages[page] = "\n".join([head, *requirements])
        return pages


def main() -> None:
    """Writes the files, or checks them."""
    pages = Pages().render()
    orphans = set(REQUIREMENTS.glob("*/*.md")) - pages.keys()
    if orphans:
        sys.exit(f"no TRLC records for {', '.join(str(page.relative_to(ROOT)) for page in sorted(orphans))}")
    stale = [page for page, body in pages.items() if not page.exists() or page.read_text(encoding="utf-8") != body]
    names = ", ".join(str(page.relative_to(ROOT)) for page in stale)
    if "--check" in sys.argv[1:]:
        if stale:
            sys.exit(f"out of date, run `just requirements`: {names}")
        return
    for page in stale:
        _ = page.write_text(pages[page], encoding="utf-8")
    print(f"wrote {names}" if stale else "requirements are up to date")


if __name__ == "__main__":
    main()
