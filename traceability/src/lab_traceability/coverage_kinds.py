"""Counts the requirements in a LOBSTER report by the kind of evidence that covers them.

LOBSTER shows a tested requirement that stands alone, one covered only by review, and an assumption all as JUSTIFIED.
The counts are printed, and written into the report, whose HTML page shows them at the top.

Usage: `lab-coverage-kinds <report.lobster>`
"""

import json
import sys
from collections import Counter
from pathlib import Path
from typing import Any

KINDS = ("Tested", "Tested, standing alone", "Review only", "Assumptions", "Not covered")


def kinds(report: dict[str, Any]) -> dict[str, int]:
    """How many requirements each kind of evidence covers."""
    items = {item["tag"]: (level["kind"], item) for level in report["levels"] for item in level["items"]}

    def tested(tag: str) -> bool:
        """Whether a passing test traces to the requirement, or to one that refines it."""
        kind, item = items[tag]
        return kind == "activity" or (kind == "requirements" and any(map(tested, item["ref_down"])))

    def kind_of(tag: str) -> str:
        item = items[tag][1]
        if item["tracing_status"] not in ("OK", "JUSTIFIED"):
            return "Not covered"
        if item.get("kind") == "Assumption":
            return "Assumptions"
        if not tested(tag):
            return "Review only"
        return "Tested, standing alone" if item["just_up"] else "Tested"

    counts = Counter(kind_of(tag) for tag, (kind, _) in items.items() if kind == "requirements")
    return {kind: counts[kind] for kind in KINDS}


def main() -> None:
    """Adds the counts to the report given."""
    if len(sys.argv) != len(["script", "report"]):
        sys.exit(__doc__)
    path = Path(sys.argv[1])
    report = json.loads(path.read_text(encoding="utf-8"))
    counts = kinds(report)
    # As text, since LOBSTER leaves out a count of zero.
    report["custom_data"] = {kind: str(count) for kind, count in counts.items()}
    _ = path.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print("Requirements:", "; ".join(f"{kind.lower()}: {count}" for kind, count in counts.items()))


if __name__ == "__main__":
    main()
