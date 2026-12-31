# Architecture

Workflows choose the recipes, and each automation cell runs them with its own runner and gateway.

The runner carries out the recipe and the gateway looks after the devices.
All three parts are kept separate so that when one fails, the others can carry on or make the cell safe, depending on the policy.

## One slice at a time

The project is built in slices, an idea borrowed from [Shape Up](https://basecamp.com/shapeup/3.2-chapter-11): instead of finishing one layer and then the next, take a thin vertical slice through all of them and get it working before adding more.
This allows for faster feedback cycles and end-to-end verification.

The first slice, in progress, is an automation cell with one device, taken all the way: from a workflow, through a recipe, down to the device's own protocol, with the failures along the way included.
A second, identical cell then shows recipes shared between the two.
Later slices add more devices, SiLA 2 and agents.

## How recipes reach the cells

A workflow puts each recipe in a queue, and the facility dispatcher picks it up and hands it to a cell that can run it.
There, the runner turns the recipe into commands for the devices.
Progress and results travel back the same way, so the workflow can choose what to run next.

The diagram also shows where the usual lab systems fit: the LIMS (samples and tests) and the ELN (the lab notebook) connect from outside, while orchestration and dispatch do part of the work of an MES (running the work on the floor).

| In the diagram | Meaning |
|---|---|
| Blue | Part of the first slice; the [status page](status.md) says what runs today. |
| Grey | Not built here: adjacent lab systems. |
| Light purple background | Work that is part of an MES. |
| Dashed or dotted | Planned, see [Later](status.md#later). |

```mermaid
flowchart TB
    lims["<b>LIMS</b><br/>samples and tests"]
    eln["<b>ELN</b><br/>the lab notebook"]
    platform["<b>Platform</b><br/>one API for many labs"]

    subgraph orch["Orchestration"]
        wf["<b>Workflow</b><br/>Python, one run per recipe"]
        prefect["<b>Prefect server</b><br/>queue and run history"]
    end

    subgraph facility["Lab facility"]
        subgraph dispatch["Dispatch"]
            worker["<b>Facility dispatcher</b><br/>Prefect worker, Python, several copies"]
        end
        subgraph cell["Lab cell A"]
            runner["<b>Recipe runner</b><br/>Rust, one recipe at a time"]
            hist[("<b>Run history</b><br/>SQLite")]
            subgraph gateway["Gateway"]
                api["<b>Cell API</b><br/>gRPC, devices by ID"]
                sila["<b>SiLA 2 servers</b><br/>one per device"]
                core["<b>Cell core</b><br/>lease, runs, safe state,<br/>device actors"]
            end
            viz["<b>Live view</b><br/>Foxglove, MCAP"]
            dev["<b>IKA RCT digital</b><br/>simulated by labsim"]
            pump["<b>Tricontinent C-series</b><br/>syringe pump and valve"]
            polar["<b>Polar Bear Plus</b><br/>reaction platform"]
            buchi["<b>Büchi R-300</b><br/>rotary evaporator"]
            robot["<b>Robot arm</b><br/>ROS 2 cobot"]
        end
        cellb["<b>Lab cell B</b><br/>its own runner, gateway and devices"]
    end

    lims <-. "test requests,<br/>results" .-> platform
    eln <-. "experiments,<br/>run records" .-> platform
    platform <-. "workflows,<br/>results" .-> wf
    wf --> prefect
    prefect -- "recipes, pulled<br/>by the dispatcher" --> worker
    worker -- "recipes,<br/>gRPC over TLS" --> runner
    worker -- "recipes,<br/>gRPC over TLS" --> cellb
    runner --> hist
    runner -- "device commands,<br/>gRPC over TLS" --> api
    api --> core
    sila --> core
    core ---> viz
    core -- "NAMUR over TCP" --> dev
    core -. "DT over TCP" .-> pump
    core -. "Modbus TCP" .-> polar
    core -. "HTTPS" .-> buchi
    core -. "Zenoh" .-> robot

    classDef container fill:#438dd5,stroke:#3c7fc0,color:#fff
    classDef external fill:#8a8a8a,stroke:#6b6b6b,color:#fff
    classDef later fill:none,stroke:#438dd5,stroke-width:2px,stroke-dasharray:6 4
    class wf,prefect,worker,runner,hist,api,core,viz,dev,cellb container
    class lims,eln external
    class platform,sila,pump,polar,buchi,robot later
    style orch fill:#c4b5fd33,stroke:#c4b5fd
    style facility fill:none,stroke:#888
    style dispatch fill:#c4b5fd33,stroke:#c4b5fd
    style cell fill:none,stroke:#888
    style gateway fill:none,stroke:#888
```

This layout is meant to give a few properties:

- **Cells can be scaled horizontally.** A new cell needs a gateway and a recipe runner, and the facility dispatcher sends it recipes from the same queue.
- **The lab accepts no connection from outside.** The worker connects out to Prefect.
- **Device commands stay inside the cell.** Only recipes cross the lab's network.
- **A recipe outlives its sender.** Once it starts, the runner in the cell owns it, so it carries on if the worker or the link to Prefect goes down.
- **A runner crash does not leave the cell unattended.** The gateway is a separate process, so it can still make the cell safe.

## Inside a cell

The gateway is meant to be the only way to the devices in a cell, letting one client at a time control them.

- **A cell is configurable.** One file, `cell.toml`, lists its devices, the driver each one uses and their settings, so a different set of devices means a different file.
- **The core looks after the cell.** It speaks each device's own protocol, keeps track of the current run and knows how to make the devices safe.
- **Control is a lease.** A client holds the cell for as long as it keeps renewing the lease; if it stops, the lease expires and the core makes the cell safe.
- **Clients use the cell API.** It is a gRPC server that describes the cell and addresses each device by its ID.
- **SiLA 2 comes later, beside the cell API.** Each device gets its own SiLA 2 server, as the standard intends, and they all share the same lease.
- **Some instruments bring their own SiLA 2 server.** The gateway drives those like any other device.

The [device actor page](architecture/device-actor.md) shows how the core runs each device, and how the rest of the gateway reads it.
The [cell description page](architecture/cell-description.md) shows how the cell API tells a client what the cell is, from the same handles.
The [capability services page](architecture/capability-services.md) shows how a client then commands and reads each device.
The [deployment page](architecture/deployment.md) shows how each cell gets only the drivers its devices need.

## When something fails

Cables come loose, programs crash and two people reach for the same device, so the design starts from what should happen next.

This is a more detailed view of three things that can go wrong, from the cell's perspective:

- **A: The connection drops** during a critical step.
- **B: A second client steps in** while the cell is in use.
- **C: The runner dies** before the recipe is finished.

Follow the numbers from top to bottom to read each diagram.
Light orange marks what goes wrong, and light green marks how it is contained and handled.

### A: The connection drops

While the connection is down, the gateway cannot reach the hotplate, so the hotplate has to make itself safe.
Its own watchdog switches heating and stirring off when it hears nothing for a set time, and they stay off until a person resets it.
The hotplate cannot report that, so the gateway works it out from how long it could not reach it, and refuses to start it again until a person confirms that it is safe.
If the connection is back before that, the gateway reads the hotplate's state before any new command, and the run carries on.

```mermaid
sequenceDiagram
    autonumber
    participant R as Recipe runner
    participant G as Gateway
    participant P as Hotplate

    R->>G: heat to 80 °C (critical)
    rect rgba(253, 186, 140, 0.28)
        G-xP: no answer
        G-->>R: device unavailable
    end
    rect rgba(134, 239, 172, 0.22)
        alt the hotplate is back in time
            R->>G: try again
            G->>P: reconnect, read its state
            G->>P: heat to 80 °C
            G-->>R: done, run flagged for review
        else it was silent for too long
            P->>P: own watchdog: all off
            G-->>R: stop, wait for a person
        end
    end
```

### B: A second client steps in

The runner holds the lease, so nobody else can control the cell until the run ends.
Anyone can still read the cell's state.

```mermaid
sequenceDiagram
    autonumber
    participant R as Recipe runner
    participant G as Gateway
    participant O as Other client

    R->>G: take the lease, start the run
    rect rgba(253, 186, 140, 0.28)
        O->>G: send a command
    end
    rect rgba(134, 239, 172, 0.22)
        G-->>O: refused, the cell is in use
    end
    O->>G: read the cell's state
    G-->>O: allowed
```

### C: The runner dies

A runner that dies stops renewing its lease, and that silence is what tells the gateway to act.
When the runner is back, it asks how the run ended and never carries on by itself.

```mermaid
sequenceDiagram
    autonumber
    participant R as Recipe runner
    participant G as Gateway
    participant P as Hotplate

    R->>G: renew the lease
    rect rgba(253, 186, 140, 0.28)
        R-xG: no more renewals
    end
    rect rgba(134, 239, 172, 0.22)
        G->>P: lease expired: all off
        R->>G: back up: what happened?
        G-->>R: cell made safe, wait for a person
    end
```

### What happens next

What happens after a failure should be a policy: some recipes can carry on, others should stop safely.
Choosing that per recipe is planned for after the first slice.

These failures are planned as demos, each with a documented command and a test in CI:

| What goes wrong | What should happen |
|---|---|
| **A:** The device's cable is pulled during a critical step | If the device is back in time, the gateway reads its state, the runner retries, and the run is flagged for an operator to review. If not, the device's own watchdog switches it off, and the workflow waits for a person. |
| **B:** A second client tries to take over during a run | It can read the cell's state, but its commands are refused. |
| **C:** The runner dies during a run | The lease expires, the gateway switches heating and stirring off, and the workflow waits for a person instead of carrying on. |
| **D:** The gateway dies during a run (no diagram) | The hotplate's own watchdog switches heating and stirring off, and the restarted gateway does not start it again until a person confirms that it is safe. |

## Components

The [components page](architecture/components.md) lists the parts of the project, what each one does and what state it is in.
