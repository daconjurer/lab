# Device layer requirements

What the lab's device layers promise, written so that every promise can be traced to the tests that verify it.

Coverage is measured per device: a device's file states what the device does for the lab, and each of its requirements names the tests that verify it.
What every device on a transport or a protocol shares is recorded once, centrally, and a device's requirements link to it under **Refines** instead of restating it.

| Folder | What it holds | Example |
|---|---|---|
| `devices/` | One file per device: its commands, what its driver guarantees on its own, and its protocol's limits as they apply to it. The coverage unit. | [`ika-rct-digital.md`](devices/ika-rct-digital.md) |
| `protocols/` | What a protocol implies for every device that speaks it. | [`namur.md`](protocols/namur.md) |
| `transports/` | How a transport behaves under faults, for every device on it. | [`line.md`](transports/line.md) |

The capability traits' contracts are not here: their conformance suites in `lab-capabilities` verify them, and their doc comments state them.

## Editing

The requirements are typed records in [TRLC](https://github.com/bmw-software-engineering/trlc), one `.trlc` file per scope, checked against the types in `model.rsl`.
The Markdown files in the three folders are generated from them: edit the `.trlc` file, then run `just requirements`.
CI fails if they are out of date.

## Format

Each requirement starts with an anchor and a heading, its name, `<scope>.<what>`, then one field per line, in the templates of a functional and non-functional requirements framework:

- **Shape:** State invariant, Operation contract, Liveness/Procedural, or Stated limit.
- **EARS pattern:** Ubiquitous, Event-driven, State-driven, Unwanted behaviour, Complex, or none for liveness and stated limits, which EARS has no pattern for.
- **Category** and **Verification tier**, for a non-functional requirement: the tier is Invariant, Threshold, Emergent or Review.
- **Requirement:** the statement itself, as Given/When/Then, If/then, or an ongoing condition with what must eventually happen.
- **Refines:** links to the protocol or transport requirements this one narrows for the device, if any.
- **Stands alone:** for a device requirement that refines nothing, why.
- **Verified by:** the tests tagged with it, the requirements that refine it, or a review.

Tests name what they verify in their doc comments:

```rust
/// Verifies: ika_rct_digital.reads
```
