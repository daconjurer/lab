<!-- Generated from device_actor.trlc by `just requirements`; do not edit. -->

# Device actor

What the gateway promises whoever commands a device through it, whatever the device: the device actor in `lab-gateway`, module `cell::actor`, which owns a device's driver, and the `DeviceHandle` that reaches it.
These promises sit above any one device, so they refine nothing.
Two contracts they rest on are traits' and sit outside these requirements, so they are named where they are used: `Driver`'s, that every call to a driver ends by itself within a bound its device's requirements state, and `CommsWatchdog`'s, that a device whose watchdog is not re-armed in time reaches its own safe state within the timeout plus `WATCHDOG_MARGIN`.
Comms-loss safety has two layers, and `device_actor.watchdog` and `device_actor.outage` serve the second.
While the gateway runs, it watches every device, and the run's safe policy decides, in context, what each one does when a device or the client is lost; that layer is planned in VS-735.
When the gateway itself is gone, only a device's own comms watchdog can act, with one fixed safe state, and the actor keeps it armed.
Until the first layer exists, the actor runs only devices with a comms watchdog: `spawn` requires `CommsWatchdog`, so the compiler checks it.
The periods are the actor's settings, `WatchdogSettings` and `StateSettings`, which the cell's configuration sets for each device; the numbers below are the ones the tests run with, the gateway's usual 30 s watchdog armed every 5 s, and a poll every second.

Tests:

- `crates/lab-gateway/tests/device_actor.rs`: the actor and its handle over a scripted driver, on a virtual clock.

<a id="device_actor.connect"></a>
## device_actor.connect: a device is connected only once it answers, set up and watched

- **Shape:** Operation contract.
- **EARS pattern:** Event-driven.
- **Requirement:** When a connection to the device opens, the actor sends the device's setup, arms its comms watchdog and reads its state back, in that order, and only then publishes the device as connected, with those readings, and serves requests.
- **Verified by:** `connecting_arms_the_watchdog_and_publishes_the_readings` in `crates/lab-gateway/tests/device_actor.rs`.

<a id="device_actor.connect_fails"></a>
## device_actor.connect_fails: a device that fails to connect is never published as connected

- **Shape:** Operation contract.
- **EARS pattern:** Unwanted behaviour.
- **Requirement:** If connecting, the setup, the arming of the watchdog or the first reading fails, then the device stays unavailable, and the actor tries again from connecting.
- **Verified by:** `a_device_that_fails_any_step_of_connecting_is_never_published_as_connected` in `crates/lab-gateway/tests/device_actor.rs`.

<a id="device_actor.state"></a>
## device_actor.state: the published state never passes an old reading for a current one

- **Shape:** State invariant.
- **EARS pattern:** Ubiquitous.
- **Requirement:** Every state the actor publishes carries the time it was taken, and the state of an unavailable device has no readings.
- **Verified by:** `connecting_arms_the_watchdog_and_publishes_the_readings`, `the_watchdog_is_armed_for_30_s_every_5_s_and_the_state_read_every_second`, `a_lost_device_is_unavailable_without_readings_until_it_is_connected_again` in `crates/lab-gateway/tests/device_actor.rs`.

<a id="device_actor.poll"></a>
## device_actor.poll: a connected device is read at its poll period

- **Shape:** Operation contract.
- **EARS pattern:** State-driven.
- **Requirement:** While the device is connected, the actor reads its state its poll period (1 s) after the last reading ended, delayed by at most the request and the arming of the watchdog under way, however many requests wait, and publishes it.
  The delay is bounded because each of those ends by itself, by `Driver`'s contract.
- **Verified by:** `the_watchdog_is_armed_for_30_s_every_5_s_and_the_state_read_every_second`, `the_watchdog_and_the_polls_keep_to_the_settings_they_are_given`, `a_flood_of_requests_holds_up_neither_the_watchdog_nor_the_polls` in `crates/lab-gateway/tests/device_actor.rs`.

<a id="device_actor.watchdog"></a>
## device_actor.watchdog: a device is never left unwatched for longer than its timeout

- **Shape:** Operation contract.
- **EARS pattern:** State-driven.
- **Category:** Safety.
- **Verification tier:** Invariant.
- **Requirement:** While the device is connected, the actor arms its comms watchdog for its settings' timeout (30 s) on connecting, and again every refresh (5 s), delayed by at most the request or the reading under way, however many requests wait.
  So when the actor stops, the device reaches its own safe state within the timeout of the last arming plus `WATCHDOG_MARGIN`, by `CommsWatchdog`'s contract.
- **Verified by:** `the_watchdog_is_armed_for_30_s_every_5_s_and_the_state_read_every_second`, `the_watchdog_and_the_polls_keep_to_the_settings_they_are_given`, `a_flood_of_requests_holds_up_neither_the_watchdog_nor_the_polls` in `crates/lab-gateway/tests/device_actor.rs`.

<a id="device_actor.reconnect"></a>
## device_actor.reconnect: a device that comes back is connected again

- **Shape:** Liveness/Procedural.
- **EARS pattern:** none.
- **Ongoing condition:** the device is unavailable, and the actor keeps trying to connect to it.
- **Eventually:** once the device answers again, the actor connects to it ([`device_actor.connect`](#device_actor.connect)) and serves requests, however long it was gone.
- **Verified by:** `a_lost_device_is_unavailable_without_readings_until_it_is_connected_again`, `attempts_to_connect_back_off_and_show_time_passing_until_the_device_returns` in `crates/lab-gateway/tests/device_actor.rs`.

<a id="device_actor.backoff"></a>
## device_actor.backoff: attempts to connect back off, and the state shows time passing

- **Shape:** Operation contract.
- **EARS pattern:** State-driven.
- **Requirement:** While the device is unavailable, the actor tries to connect at once at startup, then waits 0.5, 1, 2, 4 and then 5 s between attempts, and publishes the device as unavailable again at each failed attempt.
- **Verified by:** `attempts_to_connect_back_off_and_show_time_passing_until_the_device_returns` in `crates/lab-gateway/tests/device_actor.rs`.

<a id="device_actor.outage"></a>
## device_actor.outage: a 10 s outage does not trip the device's watchdog

- **Shape:** Operation contract.
- **EARS pattern:** Unwanted behaviour.
- **Category:** Safety.
- **Verification tier:** Invariant.
- **Requirement:** If the device stops answering for up to 10 s, then, with a 30 s timeout armed every 5 s, the actor arms its watchdog again within 30 s of the last arming, so the watchdog does not trip.
  The bound holds while each attempt to connect ends within 5 s, by `Driver`'s contract; for other settings, the relation between the outage, the timeout and the refresh is for the configuration's validation to check.
- **Verified by:** `a_10_s_outage_keeps_the_watchdog_armed_within_30_s` in `crates/lab-gateway/tests/device_actor.rs`.

<a id="device_actor.whole_requests"></a>
## device_actor.whole_requests: a request reaches the device whole, one at a time

- **Shape:** State invariant.
- **EARS pattern:** Ubiquitous.
- **Requirement:** The actor carries out the requests of every caller one at a time, each to its end even if its caller stops waiting, so the commands of one request are never interleaved with another's, nor with a poll's.
- **Verified by:** `a_request_that_started_runs_whole_without_its_caller` in `crates/lab-gateway/tests/device_actor.rs`.

<a id="device_actor.withdrawn_request"></a>
## device_actor.withdrawn_request: a request given up before it starts never reaches the device

- **Shape:** Operation contract.
- **EARS pattern:** Unwanted behaviour.
- **Requirement:** If a caller stops waiting before its request starts, then the actor drops the request and sends nothing for it, so a command cannot land after its caller has moved on.
- **Verified by:** `a_request_withdrawn_before_it_starts_never_reaches_the_device` in `crates/lab-gateway/tests/device_actor.rs`.

<a id="device_actor.command_not_resent"></a>
## device_actor.command_not_resent: an interrupted command fails and is never sent again

- **Shape:** Operation contract.
- **EARS pattern:** Unwanted behaviour.
- **Category:** Fault tolerance.
- **Verification tier:** Invariant.
- **Requirement:** If the device stops answering during a command, then the command fails with `CapabilityError::Unavailable` as soon as the driver's call ends, by `Driver`'s contract, its outcome unknown, and the actor never sends it again: sending it again is the caller's decision, to make and to record.
- **Verified by:** `a_command_in_flight_fails_at_once_and_is_never_sent_again` in `crates/lab-gateway/tests/device_actor.rs`.

<a id="device_actor.refusal"></a>
## device_actor.refusal: no request waits for a lost device to come back

- **Shape:** Operation contract.
- **EARS pattern:** Unwanted behaviour.
- **Category:** Fault tolerance.
- **Verification tier:** Invariant.
- **Requirement:** If the device is lost, then the actor refuses every waiting request with `CapabilityError::Unavailable`, and every later one at once, until the device is back.
- **Verified by:** `while_unavailable_requests_fail_at_once` in `crates/lab-gateway/tests/device_actor.rs`.
