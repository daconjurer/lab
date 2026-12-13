# lab

**Most lab devices lack an interface with the guarantees automation at scale needs, so labs cannot plug them into the software platforms that power physical AI workflows reliably.**

`lab` gives low-spec lab devices that interface: one controller per lab cell at a time, a safe state when that controller disappears, and a recording of every run.
It speaks SiLA 2, the open standard for lab automation, so any SiLA 2 client can run workflows against those devices, and other protocols can sit beside it.

<!-- GIF: Foxglove live view of a run, with a dropped connection and recovery. -->

> Status: work in progress, started 2 December 2026.
> The [status table](#status) says what runs today; everything listed as "working now" can be reproduced from a clean clone.

## What is this project about?

This project is an application of the experience I have in software engineering for automated laboratories, using my background in control systems and robotics.

I have integrated low- and high-spec lab devices, from basic TCP protocols to proprietary HTTP-based ones, and generated higher-level purpose-built protocols on top of them to connect them to the lab.
`lab` is that experience rebuilt in the open, from public device manuals.

## Why

Labs run instruments from many vendors.
Expensive instruments increasingly ship with standard interfaces such as SiLA 2, but the long tail of cheaper, older or bespoke devices does not: chillers, hotplates, stirrers and pumps that speak a few ASCII commands over a serial line, usually reached over the network through an RS-232-to-Ethernet converter.
Those devices sit at the centre of chemistry workflows, and every integration with them is a one-off: no discovery, no consistent timestamps, no replay, no single owner while a reaction runs, and no safe state when the software controlling them crashes.

A SiLA 2 client never talks to a device directly; it talks to a SiLA 2 server, one per instrument.
Instruments with native support run that server themselves.
For everything else, a `lab` gateway runs it: one gateway per lab cell, with a SiLA 2 server for each of the cell's devices, speaking the device's own protocol on one side and SiLA 2 on the other.
What the devices cannot do for themselves, one owner for the cell at a time and a safe state when that owner disappears, lives in the gateway's core, which uses no protocol: SiLA 2 is one of the gateway's servers, not the whole of it.

## Architecture

```mermaid
flowchart LR
    platform["<b>Platform, LIMS, ELN</b>"]
    other["<b>Any SiLA 2 client</b>"]

    subgraph orch["Orchestration"]
        prefect["<b>Prefect</b><br/>self-hosted, flows"]
        runner["<b>Recipe runner</b><br/>Python, sila2"]
        hist[("<b>Run history</b><br/>SQLite")]
    end

    subgraph cell["Lab cell: one gateway"]
        subgraph servers["Servers, one per protocol"]
            sila["<b>SiLA 2 servers</b><br/>sila_rust, one per device"]
            native["<b>Native API</b><br/>gRPC, by device ID"]
        end
        core["<b>Cell core</b><br/>lease, runs, safe state,<br/>device actors"]
        viz["<b>Live view</b><br/>Foxglove, MCAP"]
        dev["<b>IKA RCT digital</b><br/>labsim in the demo"]
    end

    platform -. "workflows" .-> prefect
    prefect --> runner
    runner --> hist
    runner -- "SiLA 2 over TLS" --> sila
    other -- "reads only" --> sila
    sila --> core
    native -.-> core
    core --> viz
    core -- "NAMUR over TCP" --> dev

    classDef container fill:#438dd5,stroke:#3c7fc0,color:#fff
    classDef external fill:#8a8a8a,stroke:#6b6b6b,color:#fff
    classDef described fill:none,stroke:#888,stroke-dasharray:6 4
    class prefect,runner,hist,sila,core,viz container
    class platform,other,dev external
    class native described
    style orch fill:none,stroke:#888,stroke-dasharray:6 4
    style cell fill:none,stroke:#888,stroke-dasharray:6 4
    style servers fill:none,stroke:#888
```

Blue: built in the slice. Grey: outside it. Dotted: described, not built.
The cell core holds what the devices cannot do for themselves and uses no protocol; SiLA 2 is one of the gateway's servers, and every server takes the same cell lease.

A run on a cell, with a fault on a critical action, a second client, and a runner that dies:

```mermaid
sequenceDiagram
    autonumber
    participant R as Recipe runner
    participant G as Gateway
    participant P as IKA RCT digital
    participant O as Other SiLA client

    R->>G: LockController.LockServer(lock id, timeout 30 s)
    G->>G: start run, open MCAP file
    R->>G: IkaRctDigitalHeating.SetTargetTemperature(80 °C) [lock id], critical
    G-xP: OUT_SP_1 80 (connection drops)
    G-->>R: DeviceUnavailable
    R->>R: attempt 1 failed, deviation "retried", workflow flagged
    R->>G: retry after backoff [lock id]
    G->>P: reconnect, re-arm watchdog, read state back, OUT_SP_1 80
    G-->>R: OK
    O->>G: IkaRctDigitalStirring.SetSpeed(1000)
    G-->>O: rejected: cell is locked
    O->>G: IkaRctDigitalHeating.Get_CurrentTemperature
    G-->>O: temperature (reads stay open)
    loop hold, heartbeat every 10 s
        R->>G: CellRun.KeepAlive [lock id]
    end
    Note over R: runner killed, heartbeats stop
    G->>G: lock expires after 30 s
    G->>P: STOP_1, STOP_4 (cell safe state)
    G->>G: end run as "expired", close MCAP file
    Note over R: runner restarts
    R->>G: CellRun.Get_LastRun
    G-->>R: expired, safe state applied
    R->>R: workflow needs_attention
```

| Component | Language | What it does |
|---|---|---|
| [`crates/labsim`](https://github.com/daconjurer/lab/tree/main/crates/labsim) | Rust | A lab simulator that hosts devices on their real protocols, with virtual time and fault injection: dropped connections, garbage replies, slow replies, no replies, offline periods. First device: the IKA RCT digital hotplate stirrer. |
| [`crates/lab-clock`](https://github.com/daconjurer/lab/tree/main/crates/lab-clock) | Rust | The one clock of a run, passed to every component that waits, times out or timestamps: real in production, the simulator's virtual clock under simulation. |
| [`crates/lab-transport`](https://github.com/daconjurer/lab/tree/main/crates/lab-transport) | Rust | Transports for drivers, one module each with one error type. First: line-based ASCII over TCP with timeouts, pacing and typed errors, as used by serial devices behind an RS-232-to-Ethernet converter; each device's line protocol is data. |
| [`crates/lab-drivers`](https://github.com/daconjurer/lab/tree/main/crates/lab-drivers) | Rust | Device drivers, grouped by vendor with one module per driver: a protocol client with one method per command and no lab meaning, and the capability implementations built on it. Each driver uses its device's transport and sits behind its own Cargo feature, so a cell's binary carries only its drivers. First: IKA's RCT digital. |
| [`crates/lab-capabilities`](https://github.com/daconjurer/lab/tree/main/crates/lab-capabilities) | Rust | Composable capability traits (`Heating`, `Stirring`, `CommsWatchdog`) with units, limits and a conformance suite per trait. A device implements the traits it supports. |
| [`crates/lab-gateway`](https://github.com/daconjurer/lab/tree/main/crates/lab-gateway) | Rust | The gateway for one lab cell. Its core owns one actor per device, the cell lease, runs and the safe state when a lease expires, a live Foxglove view and one MCAP file per run, and uses no protocol. Around it, one server per protocol: first SiLA 2 on [`sila_rust`](https://gitlab.com/SiLA2/sila_rust), one SiLA 2 server per device with a feature per capability of its device type, and `LockController` taking the cell lease. |
| [`runner/`](https://github.com/daconjurer/lab/tree/main/runner) | Python | `labrun`: runs a workflow of recipes and actions against a cell with the official `sila2` client, with retries, critical actions, deviations and a run history in SQLite. Workflows run on a self-hosted Prefect server: a recipe is a subflow and a step a task. |

## Status

| Working now | Next | Later |
|---|---|---|
| Nothing yet. | Simulator with fault injection, IKA driver and capability traits with conformance suites. | A platform service for many partners: API, queue, workers and monitoring, to be described in [`docs/integration/platform.md`](https://github.com/daconjurer/lab/blob/main/docs/integration/platform.md). |
| | SiLA 2 gateway over TLS with a live Foxglove view and MCAP recording. | A durable command journal in the gateway, so a crashed client can ask whether its command ran. |
| | Cell runs with `LockController`, safe state on lock expiry, and the recipe runner. | Mutual TLS and per-partner identities. |
| | Failure demos as end-to-end tests in CI. | More devices: a Cavro-protocol syringe pump next, whose dispense is not safe to resend; then chillers, Modbus and HTTP instruments. |

## Quickstart

Available once the gateway and runner land.

```sh
docker compose up -d                      # simulator and gateway
labrun run examples/heat-stir-hold.toml   # heat to 80 °C (critical), stir at 400 rpm, hold
```

Open Foxglove, connect to `ws://localhost:8765` and load [`foxglove/layout.json`](https://github.com/daconjurer/lab/blob/main/foxglove/layout.json) to watch the run live.

## Failure demos

Planned: each one will be a documented command and a test in CI.

| Demo | What happens |
|---|---|
| Cable pull during a critical setpoint | The gateway reconnects and reads the device state back, the runner retries, and the workflow completes flagged with a deviation for a scientist to review. |
| Second client during a run | A stock SiLA 2 client can read the cell's state but cannot send it commands while another client holds the lock. |
| Runner killed mid-run | Heartbeats stop, the lock expires, the gateway switches heating and stirring off, and `labrun resume` reports that the workflow needs attention instead of carrying on. |
| Gateway killed mid-run | The hotplate's own watchdog switches heating and stirring off. |

## Design decisions

Short records of the decisions behind the design will live in [`docs/adr/`](https://github.com/daconjurer/lab/tree/main/docs/adr) (not written yet):

- Why SiLA 2, what it adds over a bespoke API, and one SiLA 2 server per device in front of a protocol-neutral cell
- Composable capabilities: transport, protocol client and capability traits, with conformance suites
- Why MCAP and Foxglove
- Cell runs and safe state: the cell lease in the gateway's core, `LockController` as SiLA 2's way to take it, and what happens when its holder disappears
- Workflows and critical actions: resend versus retry, deviations, and when a workflow needs a scientist
- Onboarding a new lab partner
- Securing the link to a partner lab: outbound connections from the lab, mutual TLS, secrets, what data leaves the lab, and keeping the plaintext device link off shared networks

How a platform service builds on this will be described in [`docs/integration/platform.md`](https://github.com/daconjurer/lab/blob/main/docs/integration/platform.md), and how LIMS and ELN apps fit in will be described in [`docs/integration/lims-eln.md`](https://github.com/daconjurer/lab/blob/main/docs/integration/lims-eln.md).
