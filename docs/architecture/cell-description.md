# Cell description

How the gateway tells a client what its [cell](../architecture.md#inside-a-cell) is, through the cell API's `Cell.Describe`.

A client asks once and learns the cell's ID and, for each device, its ID, its kind, whether it can be used now, and what it can do, with the limits of each.
The answer comes from the gateway's memory, so it never waits for a device, and it describes a device that has stopped answering in full.

## Where each part comes from

Nothing in the description is configured twice: each part has one source, and the gateway only gathers them.

| Part | Source | Fixed while the gateway runs? |
|---|---|---|
| The cell's ID | `id` in the cell's `cell.toml` | Yes |
| A device's ID | its `[[device]]` table in `cell.toml` | Yes |
| A device's kind | its driver, as `ika_rct_digital` | Yes |
| A device's capabilities and their limits | its driver's declared limits, the same for every device of the kind | Yes |
| A capability's version | the `VERSION` beside its trait in `lab-capabilities`, as `heating::v1::VERSION` | Yes |
| A device's availability | the latest state its actor published | No |

The limits come from the driver, not from the device: they are what the device's manual says it accepts, declared once per kind, so they are known before the gateway connects to anything.
A cell therefore cannot advertise a device it does not run, since every device in the description is one the gateway started from `cell.toml`.

## How a description is built

When the gateway starts, it reads `cell.toml` into a `CellConfig`, which starts one actor per device and returns each device's handle.
The handles go into a `cell::Cell`, the core's cell, which keeps them ordered by device ID and refuses two with one ID.
The cell API's server gets the `Cell` itself and reaches it only through its methods, never its devices.

Each `Describe` call then runs two functions:

1. `Cell::describe` reads every handle and builds a `CellDescription`: the cell's ID, and for each device its ID, kind, capabilities and current availability.
   It names no protocol type, and the gateway builds without any protocol, which `just rust-lint` checks; so the SiLA 2 servers planned for a later phase can describe the cell from the same value.
2. `servers::cell_api::to_proto` turns that value into the proto's `CellDescription`, the one place that knows both the core's types and the proto's.

```mermaid
sequenceDiagram
    autonumber
    participant C as Client
    participant S as Cell API server
    participant D as Cell
    participant H as DeviceHandle
    participant W as State channel
    participant P as to_proto

    C->>S: Describe, over TLS
    S->>D: describe
    loop each device, ordered by ID
        D->>H: id, kind, capabilities
        H-->>D: from the handle
        D->>H: state
        H->>W: borrow the latest
        H-->>D: its availability
    end
    D-->>S: CellDescription
    S->>P: CellDescription
    P-->>S: the proto's CellDescription
    S-->>C: DescribeResponse
```

Reading a handle sends nothing to the device, as the [device actor page](device-actor.md#how-a-client-reads-a-device) explains, so a call costs the same whether the devices answer or not.

To see it, describe the demo cell, first with the simulator running, then without it:

```sh
cargo run -p labsim -- --config crates/labsim/examples/labsim.toml   # in another terminal
cargo run -p lab-gateway --example describe
```

```text
cell demo
  rct-1  ika_rct_digital  available
    heating   25 °C to 310 °C in steps of 1 °C, version 1
    stirring  0 rpm to 1500 rpm in steps of 1 rpm, version 1
```

Without the simulator, `rct-1` is `unavailable`, and its capabilities and limits are the same.

## What goes on the wire

The proto is `proto/lab/cell/v1/cell.proto`.
Each capability a device has is a typed field, and a capability it lacks is left unset, so a client checks for `heating` rather than searching a list of names.
Each capability carries the version of its contract, so a client can tell when a capability's meaning changes.

The demo cell's description, as JSON:

```json
{
  "cell": {
    "id": "demo",
    "devices": [
      {
        "id": "rct-1",
        "kind": "ika_rct_digital",
        "availability": "AVAILABILITY_AVAILABLE",
        "capabilities": {
          "heating": { "version": 1, "minCelsius": 25, "maxCelsius": 310, "stepCelsius": 1 },
          "stirring": { "version": 1, "minRpm": 0, "maxRpm": 1500, "stepRpm": 1 }
        }
      }
    ]
  }
}
```

The proto's conventions, which every message of the cell API follows:

- **Units are in the field names**, as `min_celsius`, since a `double` carries none.
- **A step is `optional`:** unset means any value in the range, which a step of 0 could not say.
- **Every enum starts with `_UNSPECIFIED = 0`**, which the server never sends, so a client that reads it knows the field was missing.
- **Values are rounded to nine decimals in the lab's unit**, so 1500 rpm goes out as 1500 and not as 1500.0000000000002, and a client that sends a limit back has it accepted.

## Availability is a snapshot

A device's availability is the only part that changes, and the description gives it as it was at the moment of the call.
It is for people and dashboards: a client that needs to follow a device reads its state, not repeated descriptions.

A copy of the description kept elsewhere, as one sent ahead to decide where a recipe can run, has an availability that is already old.
Such a copy should be matched on capabilities and limits only, which do not change while the gateway runs.

## Who can ask

The cell API runs only over TLS: there is no plaintext mode, and a client that does not trust the cell's certificate authority, or dials a name the certificate lacks, is refused.
It listens on `127.0.0.1:50051` unless `GATEWAY_CELL_API_ADDR` or `GATEWAY_CELL_API_PORT` say otherwise, so only a deliberate setting exposes it to the network.
