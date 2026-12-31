# Status

What runs today, what comes next, and what is planned for later.

## Working now

Each entry runs from a clean clone with the command under it.

- **Lab simulator:** an IKA RCT digital hotplate stirrer and a Tricontinent C3000MP syringe pump on their real protocols, with virtual time and five kinds of fault.

  ```sh
  cargo run -p labsim --example ika_rct_digital
  ```

- **Line transport, and the RCT digital's and C3000MP's drivers,** tested against the simulator, faults included.

  ```sh
  cargo test -p lab-transport -p lab-drivers
  ```

- **Capability traits,** each with a conformance suite that its drivers pass:
  - `Heating`: the RCT digital
  - `Stirring`: the RCT digital
  - `CommsWatchdog`: the RCT digital
  - `VolumeControl`: the C3000MP
  - `ValvePositioning`: the C3000MP
  - `Initialising`: the C3000MP

  ```sh
  cargo test -p lab-drivers --test ika_rct_digital_conformance --test tricontinent_c3000mp_conformance
  ```

- **Gateway device actor:** the gateway runs the devices listed in a cell's `cell.toml`, one actor each, which polls the device, keeps its watchdog armed and rides out short faults; tested against the simulator and traced to its requirements.

  ```sh
  cargo test -p lab-gateway
  ```

- **Gateway cell API:** `Cell.Describe` over TLS only, from the gateway's binary, telling a client the cell's devices, their capabilities with limits, and whether each is available now; and one service per capability, to heat, stir and read each device by its ID, with a reason for every error; tested over TLS, and through the binary on the simulator.

  ```sh
  cargo test -p lab-gateway --test cell_api --test binary
  ```

- **Live view and recording:** the gateway streams each device's readings and availability to Foxglove and records them to an MCAP file, on the cell's clock, with one topic per capability under the cell's ID, as `/demo/rct-1/heating`.
  [`foxglove/layout.json`](https://github.com/daconjurer/lab/blob/main/foxglove/layout.json) shows both.
  `GATEWAY_FOXGLOVE_PORT` and `GATEWAY_MCAP_DIR` turn them on.

  ```sh
  cargo test -p lab-gateway --test telemetry
  ```

- **SiLA 2 over TLS, as an experiment:** the official Python client against a Rust server in 13 cases, and the [certificate rules](https://github.com/daconjurer/lab/blob/main/spikes/sila-tls/README.md#certificate-rules) that came out of it.
  It needs `uv`, `openssl` and `nc`.

  ```sh
  spikes/sila-tls/matrix.sh
  ```

- **A 3D scene that follows a simulated robot arm, as an experiment:** a UR5e in Universal Robots' own simulator moves liquid between two plates, drawn in MuJoCo, with checks that the tip is where the controller says and that the arm touches nothing; how to run it is in [its README](https://github.com/daconjurer/lab/blob/main/spikes/mujoco-scene/README.md).
  The volume is a stand-in: the simulated syringe pump is not part of it yet.
  The same spike follows a UR3e, and an Opentrons Flex in Opentrons' own simulator, changed to move in real time.
  It also has a plain gantry of our own, run by grblHAL's firmware in a simulator, that fills a beaker, a vial and a flask.

## Next

- A Docker Compose stack with the simulator and the gateway.
- Cell runs with a lease, and a safe state when the lease expires.
- The recipe runner and `labrun`, its command-line client.
- Workflows on Prefect and the facility dispatcher, which together do part of the work of an MES: queueing recipes, handing them to the cells and keeping the run history.
- A second simulated cell, to share recipes between two.
- Failure demos as end-to-end tests in CI.
- Pages on how a platform service builds on this, and how it connects to a lab's existing LIMS and ELN.
- Short records of the decisions behind the design:
  - Why a gRPC cell API first, and SiLA 2 beside it
  - Composable device capabilities
  - Why MCAP and Foxglove
  - The cell lease and the safe state
  - Workflows, retries and critical actions
  - Bringing a new lab on board
  - Connecting a lab securely

## Later

- SiLA 2 servers, one per device, on the same cell lease.
- Mutual TLS between the facility dispatcher and each cell's runner, so only the dispatcher can send it recipes.
- A failure policy per recipe: carry on, or stop safely.
- A durable command journal in the gateway, so a crashed client can ask whether its command ran.
- A robot arm in a cell: a ROS 2 cobot, driven by the gateway over Zenoh.
- More devices: a syringe pump next, then chillers, the Polar Bear Plus reaction platform and the Büchi R-300 rotary evaporator.
- A platform service for many labs: API, workflow queue and monitoring, with a dispatcher in each lab.
- Agents that can trigger recipes, with a person's approval where a trained specialist judges it is needed: see [agents and robots](agents.md).

## Planned quickstart

Available once the gateway and runner land.

```sh
docker compose up -d                      # simulator and gateway
labrun run examples/heat-stir-hold.toml   # heat to 80 °C (critical), stir at 400 rpm, hold
```

Open Foxglove, connect to `ws://localhost:8765` and load `foxglove/layout.json` to watch the run live.
