# lab

**Most lab devices lack an interface with the guarantees automation at scale needs, so labs cannot plug them into the software platforms that power physical AI workflows reliably.**

`lab` gives low-spec lab devices that interface: one controller per lab cell at a time, a safe state when that controller disappears, and a recording of every run.
Each lab cell is served by one gateway, through a gRPC API for the whole cell and, beside it, SiLA 2, the open standard for lab automation, so a SiLA 2 client inside the cell can drive those devices too.

<!-- GIF: Foxglove live view of a run, with a dropped connection and recovery. -->

> Status: work in progress, started 2 December 2026.
> The [status page](docs/status.md) says what runs today; everything listed there as "working now" can be reproduced from a clean clone.

## What is this project about?

This project is an application of the experience I have in software engineering for automated laboratories, using my background in control systems and robotics.

I have integrated low- and high-spec lab devices, from basic TCP protocols to proprietary HTTP-based ones, and generated higher-level purpose-built protocol layers to connect them to the lab.
`lab` is that experience rebuilt in the open, from public device manuals.

## Why

Labs run instruments from many vendors.
Expensive instruments increasingly ship with standard interfaces such as SiLA 2, but the long tail of cheaper, older or bespoke devices does not: chillers, hotplates, stirrers and pumps that speak a few ASCII commands over a serial line, usually reached over the network through an RS-232-to-Ethernet converter.
Those devices sit at the centre of chemistry workflows, and every integration with them is a one-off: no discovery, no consistent timestamps, no replay, no single owner while a reaction runs, and no safe state when the software controlling them crashes.

The guarantees that matter in a reaction belong to the lab cell, not to one device: a hotplate and a pump work on the same flask, so they need one owner at a time and one safe state.

## Try it

Start a simulated IKA RCT digital hotplate stirrer, on its real protocol; it needs only Rust:

```sh
cargo run -p labsim --example ika_rct_digital
```

## Read more

- [Architecture](docs/architecture.md): how recipes reach the cells, what happens when something fails, the components, and the design decisions.
- [Status](docs/status.md): what works now, with the command that shows it, and what comes next.
- [Agents and robots](docs/agents.md): how AI agents will trigger recipes, and what they need first.
- [Development](docs/dev.md): the checks, the requirements trace and the docs site.
