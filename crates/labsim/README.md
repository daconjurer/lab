# labsim

A lab simulator for testing device drivers without the hardware.
It hosts simulated devices, each on its own TCP port and speaking the device's real protocol, plus one control port where tests inject faults and read the commands each device received.

## Try it

```sh
cargo run -p labsim -- --config crates/labsim/examples/labsim.toml
uv run crates/labsim/examples/try.py
```

[`examples/labsim.toml`](examples/labsim.toml) is a commented configuration.

The simulated RCT digital has its own examples in [`examples/ika_rct_digital/`](examples/ika_rct_digital/):

- `cargo run -p labsim --example ika_rct_digital` steps the model through an hour of virtual time in about a millisecond and prints a table of the plate, the medium and the stirrer as it heats, stirs and has its watchdog trip.
- `uv run crates/labsim/examples/ika_rct_digital/heat.py`, with the simulator running, does the same over TCP for about 8 min of virtual time in 25 s, reading virtual time from the control port's `time` command.
  It leaves Er02 latched, so restart the simulator before running it again.
`cargo doc -p labsim --open` documents the library, the control port commands and the fault kinds.

## How it runs

One `labsim` process with two devices:

```mermaid
flowchart LR
    drivers["drivers<br/>TCP clients"]
    harness["test harness<br/>or a person"]

    subgraph proc["labsim process: one tokio runtime"]
        main["main: run()<br/>reads labsim.toml, builds the Clock, calls Simulator::start,<br/>then waits forever holding the Simulator"]
        clock["Clock, from lab-clock<br/>start and speed, fixed for the run<br/>Copy: every task holds its own"]

        subgraph tasks["Simulator's JoinSet: aborted when the Simulator is dropped"]
            rd1["run_device task, rct-1<br/>owns the listener on :5001<br/>one client at a time, closed while offline"]
            rd2["run_device task, rct-2<br/>owns the listener on :5002"]
            rc["control::serve task<br/>owns the listener on :4100"]
        end

        s1["serve task<br/>the client of rct-1, at most one<br/>frames through the device's codec"]
        s2["serve task<br/>the client of rct-2"]
        sc["control::serve_client tasks<br/>one per control client, any number"]

        subgraph shared["shared state, behind Arc"]
            m1["model rct-1, in a Mutex<br/>its own SimDevice type"]
            ds1["DeviceState rct-1<br/>actions, fault: each in a Mutex<br/>fault_changed: Notify<br/>panic: kept for the Simulator's drop"]
            ds2["DeviceState rct-2"]
        end
    end

    main -->|"start() spawns"| rd1
    main -->|"start() spawns"| rd2
    main -->|"start() spawns"| rc
    rd1 -->|"spawns per client,<br/>aborts it when offline,<br/>ends if it panics"| s1
    rd2 -->|"spawns per client"| s2
    rc -->|"spawns per client"| sc

    drivers -->|"command lines in, replies out"| s1
    drivers --> s2
    harness -->|"fault, actions"| sc

    s1 -.->|"log the command, take the fault"| ds1
    s1 -.->|"step(now) and handle"| m1
    s1 -.->|"now(), sleep()"| clock
    s2 -.-> ds2
    s2 -.-> clock
    rd1 -.->|"offline_until, wait on fault_changed,<br/>store a panic"| ds1
    rd2 -.-> ds2
    sc -.->|"inject_fault, actions"| ds1
    sc -.-> ds2
```

Solid arrows spawn a task or carry TCP traffic; dotted arrows lock or notify shared state, or read the clock.
Every task is its own unit of concurrency on tokio's worker threads, so a slow client, an offline device or a panicking model touches only its own task.
Dropping the `Simulator` aborts its tasks, and with them every `serve` and `control::serve_client` task they spawned.
In a Rust test, the test's runtime takes the place of `main`: the test holds the `Simulator` and calls `SimControl`, which reaches the same shared state without going through the control port.

## Simulated devices

A device is a `SimDevice`: a model with a `step` to advance it in time and a `handle` for each request, plus the codec that frames its requests and replies.
A line device uses `lab_transport::line::LineCodec` with its `LineFormat`, the same framing its driver uses; [`src/echo.rs`](src/echo.rs) is the smallest example.
Each device port is generic over its device's type, so a device with another wire format, such as Modbus TCP, brings its own codec.

## Virtual time

`labsim` runs on the run's clock from `lab-clock`: real time multiplied by a speed fixed for the whole run, at most 20.
Device models, fault durations and `slow` delays all use it, and so does a driver under test given the same clock, so a fault and a client timeout mean the same at any speed.
In a Rust test, pass one `Clock` to `Simulator::start` and to the driver.
Another process anchors its clock to the run's once, at startup: the control port's `time` command replies with the clock's timestamp and speed, which `labsim::control::Time::clock` turns into an anchored `Clock`.

## When a device panics

A panic while serving a device is a bug in its model.
`labsim` prints a line naming the device to stderr and closes that device's port for good; other devices and the control port keep working.
Dropping an in-process `Simulator` then re-raises the panic, so a Rust test that runs it fails.
