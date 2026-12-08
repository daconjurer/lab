# labsim

A lab simulator for testing device drivers without the hardware.
It hosts simulated devices, each on its own TCP port and speaking the device's real protocol, plus one control port where tests inject faults, read the commands each device received and change how fast virtual time runs.

## Try it

```sh
cargo run -p labsim -- --config crates/labsim/examples/labsim.toml
python3 crates/labsim/examples/try.py
```

[`examples/labsim.toml`](examples/labsim.toml) is a commented configuration.
`cargo doc -p labsim --open` documents the library, the control port commands and the fault kinds.

## How it runs

One `labsim` process with two devices:

```mermaid
flowchart LR
    drivers["drivers<br/>TCP clients"]
    harness["test harness<br/>or a person"]

    subgraph proc["labsim process: one tokio runtime"]
        main["main: run()<br/>reads labsim.toml, calls Simulator::start,<br/>then waits forever holding the Simulator"]

        subgraph tasks["Simulator's JoinSet: aborted when the Simulator is dropped"]
            rd1["run_device task, rct-1<br/>owns the listener on :5001<br/>one client at a time, closed while offline"]
            rd2["run_device task, rct-2<br/>owns the listener on :5002"]
            rc["run_control task<br/>owns the listener on :4100"]
        end

        s1["serve task<br/>the client of rct-1, at most one"]
        s2["serve task<br/>the client of rct-2"]
        sc["serve_control tasks<br/>one per control client, any number"]

        subgraph shared["shared state, behind Arc"]
            clock["Clock<br/>Mutex&lt;Anchor&gt;"]
            ds1["DeviceState rct-1<br/>model, actions, fault: each in a Mutex<br/>fault_changed: Notify<br/>panic: kept for the Simulator's drop"]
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
    harness -->|"fault, actions, speed"| sc

    s1 -.->|"log the command, take the fault,<br/>step(now) and handle"| ds1
    s1 -.->|"now()"| clock
    s2 -.-> ds2
    s2 -.-> clock
    rd1 -.->|"offline_until, wait on fault_changed,<br/>store a panic"| ds1
    rd2 -.-> ds2
    sc -.->|"inject_fault, actions"| ds1
    sc -.-> ds2
    sc -.->|"set_speed"| clock
```

Solid arrows spawn a task or carry TCP traffic; dotted arrows lock or notify shared state.
Every task is its own unit of concurrency on tokio's worker threads, so a slow client, an offline device or a panicking model touches only its own task.
Dropping the `Simulator` aborts its tasks, and with them every `serve` and `serve_control` task they spawned.
In a Rust test, the test's runtime takes the place of `main`: the test holds the `Simulator` and calls `SimControl`, which reaches the same shared state without going through the control port.

## Virtual time

Device models see virtual time: real time multiplied by the speed factor, at most one virtual day per real second.
The speed can change while the simulator runs, and virtual time already passed is kept, so it never jumps.
Fault durations stay in real seconds, because they act on connections that clients time in real time.

## When a device panics

A panic while serving a device is a bug in its model.
`labsim` prints a line naming the device to stderr and closes that device's port for good; other devices and the control port keep working.
Dropping an in-process `Simulator` then re-raises the panic, so a Rust test that runs it fails.
