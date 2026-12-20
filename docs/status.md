# Status

Work in progress, started 2 December 2026.

## Working now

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

## Next

- The gateway, with its devices listed in a `cell.toml` file, its gRPC cell API over TLS, a live Foxglove view and MCAP recording; today only its crate and module layout exist.
- A Docker Compose stack with the simulator and the gateway.
- Cell runs with a lease, and a safe state when the lease expires.
- The recipe runner, `labrun`, and workflows on Prefect.
- A second simulated cell, to share recipes between two.
- Failure demos as end-to-end tests in CI.
- Pages on how a platform service builds on this, and how it connects to a lab's existing LIMS and ELN.
- Short records of the decisions behind the design:
  - Why a gRPC cell API first, what SiLA 2 adds beside it, and one SiLA 2 server per device in front of a protocol-neutral cell
  - Composable capabilities: transport, protocol client and capability traits, with conformance suites
  - Why MCAP and Foxglove
  - Cell runs and safe state: the cell lease in the gateway's core, taken through each server's own protocol, and what happens when its holder disappears
  - Workflows and critical actions: workflow, recipe, step and action; resend versus retry; deviations; when a workflow needs a scientist; and why Prefect never retries an action by itself
  - Onboarding a new lab partner
  - Securing a partner lab: the worker's outbound connection to Prefect, mutual TLS between the worker and each cell, secrets, what data leaves the lab, and keeping the plaintext device link off shared networks

## Later

- SiLA 2 servers, one per device, on the same cell lease.
- Mutual TLS between the facility's worker and each cell's runner, so only that worker can send it recipes.
- A durable command journal in the gateway, so a crashed client can ask whether its command ran.
- A robot arm in a cell: a ROS 2 cobot, driven by the gateway over Zenoh.
- More devices: a Cavro-protocol syringe pump next, whose dispense is not safe to resend; then chillers, the Polar Bear Plus reaction platform over Modbus TCP and the Büchi R-300 rotary evaporator over HTTPS.
- A platform service for many partners: API, workflow queue and monitoring, with the workers in the labs.
- Agents that trigger recipes behind a person's approval: see [agents and robots](agents.md).

## Planned quickstart

Available once the gateway and runner land.

```sh
docker compose up -d                      # simulator and gateway
labrun run examples/heat-stir-hold.toml   # heat to 80 °C (critical), stir at 400 rpm, hold
```

Open Foxglove, connect to `ws://localhost:8765` and load `foxglove/layout.json` to watch the run live.
