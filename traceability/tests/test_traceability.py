"""What the traceability scripts count as evidence."""

from pathlib import Path

import pytest
from lab_traceability.coverage_kinds import kinds
from lab_traceability.rust_trace import IMPLEMENTS, code_name, results, tagged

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


PUMP = """
// Implements: pump.free
fn free() {}

impl Client {
    // Implements: pump.client
    pub async fn initialise(&mut self) {}
}

impl<D: Driver<Item = u8> + Watchdog> Actor<'_, D> {
    // Implements: pump.actor
    fn serve() {}
}

impl Stateful<Volume> for Driver {
    /// Docs.
    // Implements: pump.volume
    async fn read_state(&mut self) {}
}

impl Stateful<Port> for Driver {
    fn other() {}

    // Implements: pump.port
    async fn read_state(&mut self) {}
}

impl Initialising
    for Driver
where
    Driver: Send,
{
    // Implements: pump.driver
    async fn initialise(&mut self) {}
}

// Implements: pump.after
fn after() {}
"""


def crate(path: Path, code: str) -> Path:
    """A crate named `lab` with `code` in its module `pump`."""
    source = path / "lab" / "src" / "pump.rs"
    source.parent.mkdir(parents=True)
    _ = source.write_text(code, encoding="utf-8")
    return path / "lab"


def test_methods_are_told_apart_by_type_and_trait(tmp_path: Path) -> None:
    """A client and its driver can both tag a method of the same name, and so can two impls of one trait."""
    found = tagged(crate(tmp_path, PUMP), IMPLEMENTS, code_name)
    assert {name: ids for name, (_, _, ids) in found.items()} == {
        "lab::pump::free": ["pump.free"],
        "lab::pump::Client::initialise": ["pump.client"],
        "lab::pump::Actor::serve": ["pump.actor"],
        "lab::pump::Driver::Stateful<Volume>::read_state": ["pump.volume"],
        "lab::pump::Driver::Stateful<Port>::read_state": ["pump.port"],
        "lab::pump::Driver::Initialising::initialise": ["pump.driver"],
        "lab::pump::after": ["pump.after"],
    }


def test_two_functions_of_one_name_are_refused(tmp_path: Path) -> None:
    """One of them would replace the other in the report."""
    twice = "// Implements: pump.a\nfn same() {}\n" * 2
    with pytest.raises(SystemExit, match="a second tagged function traced as lab::pump::same"):
        _ = tagged(crate(tmp_path, twice), IMPLEMENTS, code_name)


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
