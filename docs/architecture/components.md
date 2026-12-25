# Components

The parts that make up the [architecture](../architecture.md), and what state each one is in.

The cells, their devices and the simulator are in Rust:

| Component | State | What it does |
|---|---|---|
| [`crates/labsim`](https://github.com/daconjurer/lab/tree/main/crates/labsim) | Working | Simulates lab devices on their real protocols, with virtual time and faults on demand. |
| [`crates/lab-clock`](https://github.com/daconjurer/lab/tree/main/crates/lab-clock) | Working | The one clock of a run: real in production, virtual under simulation. |
| [`crates/lab-transport`](https://github.com/daconjurer/lab/tree/main/crates/lab-transport) | Working | How bytes reach a device, with timeouts, pacing and typed errors; line-based ASCII over TCP first. |
| [`crates/lab-transport-specs`](https://github.com/daconjurer/lab/tree/main/crates/lab-transport-specs) | Working | What each kind of transport is, as data. |
| [`crates/lab-device-specs`](https://github.com/daconjurer/lab/tree/main/crates/lab-device-specs) | Working | What each device says, from its manual, as data that the driver and the simulator both read. |
| [`crates/lab-drivers`](https://github.com/daconjurer/lab/tree/main/crates/lab-drivers) | Working | Device drivers, one module each, starting with the IKA RCT digital. |
| [`crates/lab-capabilities`](https://github.com/daconjurer/lab/tree/main/crates/lab-capabilities) | Working | What a device can do, as traits such as `Heating` and `Stirring`, each with a conformance suite. |
| [`crates/lab-quantities`](https://github.com/daconjurer/lab/tree/main/crates/lab-quantities) | Working | One type per quantity, so a temperature cannot be passed where a speed is expected. |
| [`crates/lab-gateway`](https://github.com/daconjurer/lab/tree/main/crates/lab-gateway) | Started | Looks after one cell's devices, lease, runs and safe state, and serves them over gRPC. |
| [`proto/lab/cell/v1`](https://github.com/daconjurer/lab/tree/main/proto/lab/cell/v1) | Started | The cell API as gRPC services, which the gateway serves and its clients are generated from. |
| `crates/lab-runner` | Planned | Runs recipes in one cell through its gateway, and keeps the run history. |

The workflows that send recipes to the cells are in Python:

| Component | State | What it does |
|---|---|---|
| `flows/` | Planned | Workflows that decide which recipe comes next, and the Prefect worker that hands recipes to the cells. |
