# lab

**Most lab devices lack an interface with the guarantees automation at scale needs, so labs cannot plug them into the software platforms that power physical AI workflows reliably.**

`lab` gives low-spec lab devices that interface: one controller per lab cell at a time, a safe state when that controller disappears, and a recording of every run.
Each lab cell is served by one gateway, through a gRPC API for the whole cell and, beside it, SiLA 2, the open standard for lab automation, so a SiLA 2 client inside the cell can drive those devices too.

<!-- GIF: Foxglove live view of a run, with a dropped connection and recovery. -->

> Status: work in progress, started 2 December 2026.
> The [status section](#status) says what runs today; everything listed as "working now" can be reproduced from a clean clone.

## What is this project about?

This project is an application of the experience I have in software engineering for automated laboratories, using my background in control systems and robotics.

I have integrated low- and high-spec lab devices, from basic TCP protocols to proprietary HTTP-based ones, and generated higher-level purpose-built protocol layers to connect them to the lab.
`lab` is that experience rebuilt in the open, from public device manuals.

## Why

Labs run instruments from many vendors.
Expensive instruments increasingly ship with standard interfaces such as SiLA 2, but the long tail of cheaper, older or bespoke devices does not: chillers, hotplates, stirrers and pumps that speak a few ASCII commands over a serial line, usually reached over the network through an RS-232-to-Ethernet converter.
Those devices sit at the centre of chemistry workflows, and every integration with them is a one-off: no discovery, no consistent timestamps, no replay, no single owner while a reaction runs, and no safe state when the software controlling them crashes.

The guarantees that matter in a reaction belong to the lab cell, not to one device: a hotplate and a pump work on the same flask, so they need one owner at a time and one safe state.
A `lab` gateway runs one cell.
Its core speaks each device's own protocol, owns the cell's lease, runs and safe state, and uses no protocol of its own.
Clients reach the core through servers beside it: a gRPC cell API that addresses devices by ID and describes the cell, and, later, SiLA 2 servers, one per device as SiLA 2 intends, all taking the same lease.
Instruments that ship their own SiLA 2 server are reached the other way, as devices the gateway drives.

## Architecture

```mermaid
flowchart TB
    platform["<b>Platform, LIMS, ELN</b>"]

    subgraph orch["Orchestration"]
        wf["<b>Workflow</b><br/>Python, sends recipes"]
        prefect["<b>Prefect server</b><br/>queue and run history"]
    end

    subgraph facility["Lab facility"]
        worker["<b>Prefect worker</b><br/>Python, several copies"]
        subgraph cell["Lab cell A"]
            runner["<b>Recipe runner</b><br/>Rust, one recipe at a time"]
            hist[("<b>Run history</b><br/>SQLite")]
            subgraph gateway["Gateway"]
                api["<b>Cell API</b><br/>gRPC, devices by ID"]
                sila["<b>SiLA 2 servers</b><br/>one per device"]
                core["<b>Cell core</b><br/>lease, runs, safe state,<br/>device actors"]
            end
            viz["<b>Live view</b><br/>Foxglove, MCAP"]
            dev["<b>IKA RCT digital</b><br/>labsim in the demo"]
            polar["<b>Polar Bear Plus</b><br/>reaction platform"]
            buchi["<b>Büchi R-300</b><br/>rotary evaporator"]
            robot["<b>Robot arm</b><br/>ROS 2 cobot"]
        end
        cellb["<b>Lab cell B</b><br/>its own runner, gateway and devices"]
    end

    platform -. "workflows" .-> wf
    wf -- "one run per recipe" --> prefect
    prefect -- "recipes, pulled<br/>by the worker" --> worker
    worker -- "recipes,<br/>gRPC over TLS" --> runner
    worker -- "recipes,<br/>gRPC over TLS" --> cellb
    runner --> hist
    runner -- "device commands,<br/>gRPC over TLS" --> api
    api --> core
    sila --> core
    core --> viz
    core -- "NAMUR over TCP" --> dev
    core -. "Modbus TCP" .-> polar
    core -. "HTTPS" .-> buchi
    core -. "Zenoh" .-> robot

    classDef container fill:#438dd5,stroke:#3c7fc0,color:#fff
    classDef external fill:#8a8a8a,stroke:#6b6b6b,color:#fff
    classDef later fill:none,stroke:#438dd5,stroke-width:2px,stroke-dasharray:6 4
    class wf,prefect,worker,runner,hist,api,core,viz,cellb container
    class platform,dev external
    class sila,polar,buchi,robot later
    style orch fill:none,stroke:#888
    style facility fill:none,stroke:#888
    style cell fill:none,stroke:#888
    style gateway fill:none,stroke:#888
```

| In the diagram | Meaning |
|---|---|
| Blue | In the slice's scope; the [status section](#status) says what runs today. |
| Grey | Outside the slice. |
| Dashed outline | Planned, see [Later](#later). |
| Dotted line | Described, not built. |
| Cell core | Uses no protocol: each server translates its own protocol onto it, and every server takes the same cell lease. |

To add a cell, add a gateway and a recipe runner; the facility's worker sends it recipes from the same queue.
The worker connects out to Prefect, so the lab accepts no connection from outside.
Only recipes cross the lab's network, and device commands stay inside the cell.
Once a recipe starts, the runner in the cell owns it, so it carries on if the worker or the link to Prefect goes down.
The runner knows recipes and the gateway knows devices.
They are separate processes so that the gateway can still make the cell safe when the runner crashes.

A run on a cell, with a fault on a critical action, a second client, and a runner that dies:

```mermaid
sequenceDiagram
    autonumber
    participant R as Recipe runner
    participant G as Gateway
    participant P as IKA RCT digital
    participant O as Other client

    R->>G: Cell.AcquireLease(timeout 30 s)
    G-->>R: lease token
    G->>G: start run, open MCAP file
    R->>G: Heating.SetTargetTemperature(rct-1, 80 °C) [token], critical
    G-xP: OUT_SP_1 80 (connection drops)
    G-->>R: UNAVAILABLE: device unavailable
    R->>R: attempt 1 failed, deviation "retried", workflow flagged
    R->>G: retry after backoff [token]
    G->>P: reconnect, re-arm watchdog, read state back, OUT_SP_1 80
    G-->>R: OK
    O->>G: Stirring.SetTargetSpeed(rct-1, 1000 rpm)
    G-->>O: FAILED_PRECONDITION: cell is leased
    O->>G: Heating.GetHeatingState(rct-1)
    G-->>O: temperature (reads stay open)
    loop hold, renew every 10 s
        R->>G: Cell.RenewLease [token]
    end
    Note over R: runner killed, renewals stop
    G->>G: lease expires after 30 s
    G->>P: STOP_1, STOP_4 (cell safe state)
    G->>G: end run as "expired", close MCAP file
    Note over R: runner restarts
    R->>G: Cell.GetLastRun
    G-->>R: expired, safe state applied
    R->>R: workflow needs_attention
```

The cells, their devices and the simulator are in Rust:

| Component | State | What it does |
|---|---|---|
| [`crates/labsim`](https://github.com/daconjurer/lab/tree/main/crates/labsim) | Working | A lab simulator that hosts devices on their real protocols, with virtual time and fault injection: dropped connections, garbage replies, slow replies, no replies, offline periods. First device: the IKA RCT digital hotplate stirrer. |
| [`crates/lab-clock`](https://github.com/daconjurer/lab/tree/main/crates/lab-clock) | Working | The one clock of a run, passed to every component that waits, times out or timestamps: real in production, the simulator's virtual clock under simulation. |
| [`crates/lab-transport`](https://github.com/daconjurer/lab/tree/main/crates/lab-transport) | Working | Transports for drivers, one module each with one error type. First: line-based ASCII over TCP with timeouts, pacing and typed errors, as used by serial devices behind an RS-232-to-Ethernet converter; each device's line protocol is data. |
| [`crates/lab-transport-specs`](https://github.com/daconjurer/lab/tree/main/crates/lab-transport-specs) | Working | What each kind of transport is, as data with no behaviour: the definitions a device's spec is written in. |
| [`crates/lab-device-specs`](https://github.com/daconjurer/lab/tree/main/crates/lab-device-specs) | Working | What each device says, from its manual: its protocol as data and pure functions. The driver and the simulator both read it, so the two cannot drift. |
| [`crates/lab-drivers`](https://github.com/daconjurer/lab/tree/main/crates/lab-drivers) | Working | Device drivers, grouped by vendor with one module per driver: a protocol client with one method per command and no lab meaning, and the capability implementations built on it. Each driver uses its device's transport and sits behind its own Cargo feature, so a cell's binary carries only its drivers. First: IKA's RCT digital. |
| [`crates/lab-capabilities`](https://github.com/daconjurer/lab/tree/main/crates/lab-capabilities) | Working | Composable capability traits (`Heating`, `Stirring`, `CommsWatchdog`) with units, limits and a conformance suite per trait. A device implements the traits it supports. |
| [`crates/lab-quantities`](https://github.com/daconjurer/lab/tree/main/crates/lab-quantities) | Working | One strong type per quantity (`Temperature`, `RotationalSpeed`, `Time`) and the limits it is checked against, so a temperature cannot be passed where a speed is expected. |
| [`crates/lab-gateway`](https://github.com/daconjurer/lab/tree/main/crates/lab-gateway) | Started | The gateway for one lab cell. Its core owns one actor per device, the cell lease, runs and the safe state when a lease expires, and uses no protocol. Around it, one server per protocol, each behind its own Cargo feature: first a gRPC cell API on tonic that describes the cell and addresses devices by ID, then SiLA 2 servers on [`sila_rust`](https://gitlab.com/SiLA2/sila_rust), one per device. A live Foxglove view and one MCAP file per run. |
| `crates/lab-runner` | Planned | The recipe runner for one lab cell, beside its gateway. It runs recipes made of steps and actions through the cell API, with retries, critical actions, deviations and a run history in SQLite. Recipes arrive over its own gRPC API, where sending the same run twice runs it once. `labrun` is its command-line client. |

The workflows that send recipes to the cells are in Python:

| Component | State | What it does |
|---|---|---|
| `flows/` | Planned | The workflows and the Prefect worker, on a self-hosted Prefect server. A workflow decides which recipe comes next; the worker hands each recipe to a cell that can run it and reports its steps back to Prefect. |

## Status

### Working now

Each entry runs from a clean clone with the command under it.

- **Lab simulator:** an IKA RCT digital hotplate stirrer on its real protocol, with virtual time and five kinds of fault.

  ```sh
  cargo run -p labsim --example ika_rct_digital
  ```

- **Line transport and RCT digital driver,** tested against the simulator, faults included.

  ```sh
  cargo test -p lab-transport -p lab-drivers
  ```

- **Capability traits:** `Heating`, `Stirring` and `CommsWatchdog`, each with a conformance suite that the driver passes.

  ```sh
  cargo test -p lab-drivers --test ika_rct_digital_conformance
  ```

- **SiLA 2 over TLS, as an experiment:** the official Python client against a Rust server in 13 cases, and the [certificate rules](https://github.com/daconjurer/lab/blob/main/spikes/sila-tls/README.md#certificate-rules) that came out of it.
  It needs `uv`, `openssl` and `nc`.

  ```sh
  spikes/sila-tls/matrix.sh
  ```

### Next

- The gateway, with its gRPC cell API over TLS, a live Foxglove view and MCAP recording; today only its crate and module layout exist.
- A Docker Compose stack with the simulator and the gateway.
- Cell runs with a lease, and a safe state when the lease expires.
- The recipe runner, `labrun`, and workflows on Prefect.
- Failure demos as end-to-end tests in CI.

### Later

- SiLA 2 servers, one per device, on the same cell lease.
- Mutual TLS between the facility's worker and each cell's runner, so only that worker can send it recipes.
- A durable command journal in the gateway, so a crashed client can ask whether its command ran.
- A robot arm in a cell: a ROS 2 cobot, driven by the gateway over Zenoh.
- More devices: a Cavro-protocol syringe pump next, whose dispense is not safe to resend; then chillers, the Polar Bear Plus reaction platform over Modbus TCP and the Büchi R-300 rotary evaporator over HTTPS.
- A platform service for many partners: API, workflow queue and monitoring, with the workers in the labs.
- Agents that trigger recipes behind a person's approval: see [agents and robots](#planned-agents-and-robots).

## Quickstart

Available once the gateway and runner land.

```sh
docker compose up -d                      # simulator and gateway
labrun run examples/heat-stir-hold.toml   # heat to 80 °C (critical), stir at 400 rpm, hold
```

Open Foxglove, connect to `ws://localhost:8765` and load `foxglove/layout.json` to watch the run live.

## Failure demos

Planned: each one will be a documented command and a test in CI.

| Demo | What happens |
|---|---|
| Cable pull during a critical setpoint | The gateway reconnects and reads the device state back, the runner retries, and the workflow completes flagged with a deviation for a scientist to review. |
| Second client during a run | A second client can read the cell's state but cannot send it commands while another client holds the lease; once the SiLA 2 servers land, a stock SiLA 2 client is refused the same way. |
| Runner killed mid-run | Lease renewals stop, the lease expires, the gateway switches heating and stirring off, and `labrun resume` reports that the workflow needs attention instead of carrying on. |
| Gateway killed mid-run | The hotplate's own watchdog switches heating and stirring off. |

## Planned: agents and robots

None of this is built yet.

- **Agents write recipes and trigger them.** A person approves each run before it starts on real hardware.
- **One way in.** Agents and people ask for runs through one central recipe service.
  An agent never reaches a cell directly, so it cannot send a hardware command that has no meaning for the lab.
- **One kind of recipe.** A recipe written by an agent and one written by a person have the same format and meet the same checks, cell lease, device limits and critical actions.
  Who wrote it and who approved it are metadata.
- **Tools.** MCP servers are the agents' way in, Inspect AI evaluates the agents, and Prefect runs the workflows.
- **Robots.** A Zenoh bridge connects a ROS 2 cobot.

Besides the recipe service, three things have to exist first.
Each cell must know who is sending it recipes, so that "one way in" is enforced and not a convention.
An approval must be tied to the exact recipe and run, so that an edited recipe or a second run needs a new one.
The gateway must keep a command journal before it drives anything that moves, because a movement is not safe to resend.

## Design decisions

Short records of the decisions behind the design will live in `docs/adr/` (not written yet):

- Why a gRPC cell API first, what SiLA 2 adds beside it, and one SiLA 2 server per device in front of a protocol-neutral cell
- Composable capabilities: transport, protocol client and capability traits, with conformance suites
- Why MCAP and Foxglove
- Cell runs and safe state: the cell lease in the gateway's core, taken through each server's own protocol, and what happens when its holder disappears
- Workflows and critical actions: workflow, recipe, step and action; resend versus retry; deviations; when a workflow needs a scientist; and why Prefect never retries an action by itself
- Onboarding a new lab partner
- Securing a partner lab: the worker's outbound connection to Prefect, mutual TLS between the worker and each cell, secrets, what data leaves the lab, and keeping the plaintext device link off shared networks

How a platform service builds on this will be described in `docs/integration/platform.md`, and how LIMS and ELN apps fit in will be described in `docs/integration/lims-eln.md`.
