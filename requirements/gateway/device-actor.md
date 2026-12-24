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
- **Requirement:** When a connection to the device opens, the actor sends the device's setup, arms its comms watchdog and reads its state back, in that order, and only then publishes the device as connected, with those readings.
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
- **Requirement:** While the device is connected, the actor reads its state its poll period (1 s) after the last reading ended, delayed by at most an arming of the watchdog under way, and publishes it.
  The delay is bounded because the arming ends by itself, by `Driver`'s contract.
- **Verified by:** `the_watchdog_is_armed_for_30_s_every_5_s_and_the_state_read_every_second`, `the_watchdog_and_the_polls_keep_to_the_settings_they_are_given` in `crates/lab-gateway/tests/device_actor.rs`.

<a id="device_actor.watchdog"></a>
## device_actor.watchdog: a device is never left unwatched for longer than its timeout

- **Shape:** Operation contract.
- **EARS pattern:** State-driven.
- **Category:** Safety.
- **Verification tier:** Invariant.
- **Requirement:** While the device is connected, the actor arms its comms watchdog for its settings' timeout (30 s) on connecting, and again every refresh (5 s), delayed by at most a reading under way.
  So when the actor stops, the device reaches its own safe state within the timeout of the last arming plus `WATCHDOG_MARGIN`, by `CommsWatchdog`'s contract.
- **Verified by:** `the_watchdog_is_armed_for_30_s_every_5_s_and_the_state_read_every_second`, `the_watchdog_and_the_polls_keep_to_the_settings_they_are_given` in `crates/lab-gateway/tests/device_actor.rs`.

<a id="device_actor.reconnect"></a>
## device_actor.reconnect: a device that comes back is connected again

- **Shape:** Liveness/Procedural.
- **EARS pattern:** none.
- **Ongoing condition:** the device is unavailable, and the actor keeps trying to connect to it.
- **Eventually:** once the device answers again, the actor connects to it ([`device_actor.connect`](#device_actor.connect)), however long it was gone.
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
