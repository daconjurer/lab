# Device layer and gateway requirements

What the lab's device layers and the gateway above them promise, written so that every promise can be traced to the tests that verify it.

Coverage is measured per device: a device's file states what the device does for the lab, and each of its requirements names the tests that verify it.
What every device on a transport shares is recorded once, centrally, and a device's requirements link to it under **Refines** instead of restating it.
What a requirement takes as given, about a device, its protocol or the driver's caller, is an assumption: a record of its own, checked by review, which the requirements that need it link to under **Relies on**.
Each requirement holds one promise that can fail on its own, so that the tests tagged with it fail when it breaks.

| Folder | What it holds | Example |
|---|---|---|
| `devices/` | One file per device: its commands, what its driver guarantees on its own, and its protocol's limits as they apply to it. The coverage unit. | [`ika-rct-digital.md`](devices/ika-rct-digital.md) |
| `protocols/` | What the drivers assume about a protocol, for every device that speaks it. | [`namur.md`](protocols/namur.md) |
| `transports/` | How a transport behaves under faults, for every device on it. | [`line.md`](transports/line.md) |
| `gateway/` | What the gateway promises whoever commands a device through it, whatever the device. | [`device-actor.md`](gateway/device-actor.md) |

The capability traits' contracts are not here: their conformance suites in `lab-capabilities` verify them, and their doc comments state them.

## Editing

The requirements are typed records in [TRLC](https://github.com/bmw-software-engineering/trlc), one `.trlc` file per scope, checked against the types in `model.rsl`.
The Markdown files in the three folders are generated from them: edit the `.trlc` file, then run `just requirements`.
CI fails if they are out of date.

## Format

Each requirement starts with an anchor and a heading, its name, `<scope>.<what>`, then one field per line, in the templates of a functional and non-functional requirements framework:

- **Shape:** State invariant, Operation contract, or Liveness/Procedural.
- **EARS pattern:** Ubiquitous, Event-driven, State-driven, Unwanted behaviour, Optional, Complex, or none for liveness, which EARS has no pattern for.
- **Category** and **Verification tier**, for a non-functional requirement: the tier is Invariant, Threshold, Emergent or Review.
- **Requirement:** the statement itself, as Given/When/Then, If/then, or an ongoing condition with what must eventually happen.
- **Refines:** links to the protocol or transport requirements this one narrows for the device, if any.
- **Relies on:** links to the assumptions this one takes as given, if any.
- **Stands alone:** for a device requirement that refines nothing and relies on nothing, why.
- **Verified by:** the tests tagged with it, the requirements that refine it, or a review.

An assumption has a **Kind**, about the device or its protocol, or of use, on whoever calls the driver, then the **Assumption** itself, the requirements that rely on it, and the review that checks it.

Tests name what they verify in their doc comments:

```rust
/// Verifies: ika_rct_digital.reads
```
