# Device actor

How the gateway's [cell core](../architecture.md#inside-a-cell) runs each device.

Every device in a cell gets an actor: one task that owns the device's driver and its connection.
Nothing else talks to the device, so its commands never interleave.
The rest of the gateway sees the device only through its handle.

## How an actor comes to exist

`actor::spawn` starts the actor and returns two things: the handle, to read the device, and the task, which keeps the actor running.
The device is published as unavailable until the actor has connected, set it up, armed its watchdog, if it has one, and read it back.
From then on the actor polls the device and re-arms its watchdog at the periods its settings give, usually every second and every 5 s.
The watchdog is the backstop for when the gateway itself is gone, with one fixed safe state.
While the gateway runs, what it does about a lost device or client is the run's safe policy, which knows the context, and is planned in VS-735; until then, no device without a watchdog of its own is plugged into a cell, although the actor can run one: it never arms it, and does everything else the same.
When any call fails, it publishes the device as unavailable again and reconnects, with a growing wait between attempts.

```mermaid
sequenceDiagram
    autonumber
    participant C as Caller of spawn
    participant S as actor::spawn
    participant W as State channel
    participant A as Device actor
    participant D as Device

    C->>S: spawn(id, config, settings, clock)
    S->>W: open it, with the device unavailable
    S->>A: start it, on its own task
    S-->>C: DeviceHandle and DeviceTask
    A->>D: connect and set up
    A->>D: arm the watchdog
    A->>D: read the state
    A->>W: publish: available, with readings
    loop until a call fails
        A->>D: read the state, every poll period
        A->>W: publish it
        A->>D: arm the watchdog, every refresh
    end
    A->>W: publish: unavailable, no readings
    Note over A,D: reconnect, from step 5
```

## How a client reads a device

The handle answers from what it holds and from the state channel, so reading never sends anything to the device.
What the device is and what it can do are fixed when the actor starts, so they are known even while it is unavailable.
A client that follows the device rather than asking for its state takes its own receiver on the channel, which wakes it when a new state is published.
The channel holds only the latest state, so a client that falls behind skips to it and never sees the states in between.

Dropping the task stops the actor and leaves the device to its own watchdog.
The device is published as unavailable for good, so no handle reads a device that nothing runs as available.

```mermaid
sequenceDiagram
    autonumber
    participant C as Client
    participant H as DeviceHandle
    participant W as State channel
    participant A as Device actor

    C->>H: id, kind, capabilities
    H-->>C: from the handle
    A->>W: publish the state
    C->>H: state
    H->>W: borrow the latest
    H-->>C: DeviceState
    C->>H: states
    H-->>C: a receiver of its own
    W-->>C: each new state, as it is published
    C->>A: drop the DeviceTask
    A->>W: publish: unavailable, no readings
    Note over A: stops, the device is left to its watchdog
    C->>H: state
    H-->>C: unavailable
```

## How the actor sets a device's availability

The actor moves the device between three states of availability, and the handle's callers see each one in the state and in how their requests are treated.
Each transition below names the actor's method that makes it, and the table says what goes on within each.
Availability is not the connection, which the transport calls the device's link: a device whose connection is lost stays recovering, and its requests wait, until its recovery window ends.

```mermaid
stateDiagram-v2
    [*] --> Unavailable: spawn
    Unavailable --> Available: reconnect
    Available --> Recovering: serve, the device is lost
    Recovering --> Available: reconnect, within the window
    Recovering --> Unavailable: reconnect, after the window
    Available --> Unavailable: supervise, a panic
    Unavailable --> [*]: the task is dropped
```

Dropping the task, whatever the availability, publishes the device as unavailable and ends the actor: no reconnecting follows.

| Availability | The actor | The state | A request |
|---|---|---|---|
| Unavailable | In `reconnect`: tries `connect` after each `backoff`, and publishes the device as unavailable again after each failed attempt | No readings | Refused at once with `Unavailable` |
| Available | In `serve`: polls at its poll period, arms the watchdog every refresh, and carries out requests one at a time | The readings of the last poll, with their time | Carried out, after the request, poll or arming under way |
| Recovering | In `reconnect`, for at most its recovery window (usually 5 s) from when `serve` found the device lost: tries `connect` as when unavailable | The last readings, with the time they were taken | Waits in the mailbox, and is carried out once the device is back |

`connect` sets the device up, arms its watchdog and reads it back, and only then does `reconnect` publish it as available.

The device is lost when a call to the driver fails with `Unavailable`, or when three polls in a row get a reply that makes no sense; one such reply alone keeps the connection, and an arming it garbles is tried again after a poll period.
Then `serve` returns, and `run` opens the recovery window and publishes the device as recovering.

- **Back within the window:** `serve` first asks again the read the device was lost on, once; a command that was under way has already failed with `Unavailable`, and is never sent again.
- **Not back when the window ends,** even in the middle of an attempt to connect: `reconnect` publishes the device as unavailable, refuses the read it held and every request waiting, and refuses every later one at once.
- **A panic, whatever the availability:** `supervise` publishes the device as unavailable, and starts a new actor on the same channels, so the handles keep working; only the request under way is lost.

## When a person has to confirm the device

A gateway that has just started cannot know how long it was down, or what happened to its devices meanwhile.
When in doubt, it does not start one: each device has a `SafetyGuard`, which begins closed, with or without a watchdog.

The guard closes again once the device's watchdog may have run out.
A device left unwatched for as long as its timeout has probably switched itself off, and not every device can say so: the RCT digital shows Er02 on its display and reports nothing, so a start would look accepted while the plate stays cold.
The guard compares the time since the actor last armed the watchdog with the timeout, whenever an arming is answered, an attempt to connect fails, or a start arrives.

While the guard is closed, the state says that the device needs confirmation, beside its availability: it can answer, and be read and stopped, but requests that start it are refused with `NeedsConfirmation`, which trying again does not help.
A person checks the device, and confirms that it is safe with the cell API's `Cell.ConfirmSafe`, once it is available; reconnecting never does.
A confirmation given before the guard last found that the watchdog may have run out, or while it still cannot be armed, fails with `Unavailable`, and has to be given again.

This is how the actor treats a request once the device is available:

```mermaid
flowchart TD
    request["A request, for an available device"] --> starts{"Would it start<br/>heating or stirring?"}
    starts -- "no: a read or a stop" --> carry["Carry it out"]
    starts -- yes --> guard{"Is the guard open?"}
    guard -- yes --> carry
    guard -- no --> refuse["Refuse with NeedsConfirmation"]
    refuse --> confirm["A person checks the device, and<br/>Cell.ConfirmSafe opens the guard"]
```

The guard is the one owner of that answer, and the published state is a copy of it for clients.
It outlives a panic of the actor, and is kept in memory only, so each device needs one confirmation after every start of the gateway.
