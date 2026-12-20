"""What the traceability scripts count as evidence."""

from pathlib import Path

from lab_traceability.coverage_kinds import kinds
from lab_traceability.rust_trace import results

JUNIT = """<?xml version="1.0" encoding="UTF-8"?>
<testsuites name="nextest-run">
  <testsuite name="lab-drivers::sim">
    <testcase name="passes" classname="lab-drivers::sim"/>
    <testcase name="fails" classname="lab-drivers::sim"><failure type="test failure"/></testcase>
  </testsuite>
  <testsuite name="lab-transport::transport">
    <testcase name="module::fails" classname="lab-transport::transport"/>
  </testsuite>
</testsuites>
"""


def test_results_are_told_apart_by_test_binary(tmp_path: Path) -> None:
    """A test that failed does not pass because another crate has one with its name."""
    junit = tmp_path / "junit.xml"
    _ = junit.write_text(JUNIT, encoding="utf-8")
    assert results(junit) == {
        ("lab-drivers::sim", "passes"): "ok",
        ("lab-drivers::sim", "fails"): "fail",
        ("lab-transport::transport", "fails"): "ok",
    }


def requirement(tag: str, status: str, refs: list[str], just_up: list[str]) -> dict[str, object]:
    """One requirement as LOBSTER reports it."""
    return {"tag": tag, "tracing_status": status, "ref_down": refs, "just_up": just_up}


def test_requirements_are_counted_by_their_evidence() -> None:
    """Code alone is not a test, and a shared requirement is tested through the one that refines it.

    An assumption is counted apart, though tested requirements rely on it.
    """
    requirements = [
        requirement("shared", "OK", ["refines"], []),
        requirement("refines", "OK", ["test"], []),
        requirement("alone", "JUSTIFIED", ["test"], ["its own"]),
        requirement("reviewed", "JUSTIFIED", ["code"], []),
        requirement("missing", "MISSING", [], []),
        requirement("assumed", "JUSTIFIED", ["refines"], []) | {"kind": "Assumption"},
    ]
    report = {
        "levels": [
            {"kind": "requirements", "items": requirements},
            {"kind": "activity", "items": [{"tag": "test"}]},
            {"kind": "implementation", "items": [{"tag": "code"}]},
        ],
    }
    assert kinds(report) == {
        "Tested": 2,
        "Tested, standing alone": 1,
        "Review only": 1,
        "Assumptions": 1,
        "Not covered": 1,
    }
