<!-- Generated from device_actor.trlc by `just requirements`; do not edit. -->

# Device actor

What the gateway promises whoever commands a device through it, whatever the device: the device actor in `lab-gateway`, module `cell::actor`, which owns a device's driver, and the `DeviceHandle` that reaches it.
These promises sit above any one device, so they refine nothing.

Tests:

- `crates/lab-gateway/tests/device_actor.rs`: the actor and its handle over a scripted driver, on a virtual clock.

<a id="device_actor.connect"></a>
## device_actor.connect: a device is connected only once it answers, set up and watched

- **Shape:** Operation contract.
- **EARS pattern:** Event-driven.
- **Requirement:** When a connection opens, then the actor sends the device's setup, arms its comms watchdog and reads its state back, in that order, and only then publishes the device as connected, with those readings.
- **Verified by:** `connecting_arms_the_watchdog_and_publishes_the_readings` in `crates/lab-gateway/tests/device_actor.rs`.

<a id="device_actor.state"></a>
## device_actor.state: the published state never passes an old reading for a current one

- **Shape:** Operation contract.
- **EARS pattern:** State-driven.
- **Requirement:** While the device is connected, the actor reads its state 1 s after the last reading, delayed by at most the watchdog's arming, and publishes it with its time.
- **Invariant:** an unavailable device is published without readings.
- **Verified by:** `the_watchdog_is_armed_every_5_s_and_the_state_read_every_second`, `a_lost_device_is_unavailable_without_readings_until_it_is_connected_again` in `crates/lab-gateway/tests/device_actor.rs`.

<a id="device_actor.watchdog"></a>
## device_actor.watchdog: the device's watchdog stays armed while the actor runs, and trips when it stops

- **Shape:** Operation contract.
- **EARS pattern:** State-driven.
- **Category:** Fault tolerance.
- **Verification tier:** Invariant.
- **Requirement:** While the device is connected, the actor arms its comms watchdog for 30 s every 5 s, delayed by at most the reading under way.
  If the actor stops, then a device with a watchdog goes to its own safe state within 30 s of the last arming.
- **Verified by:** `the_watchdog_is_armed_every_5_s_and_the_state_read_every_second` in `crates/lab-gateway/tests/device_actor.rs`.

<a id="device_actor.reconnect"></a>
## device_actor.reconnect: a device that comes back is connected again

- **Shape:** Liveness/Procedural.
- **EARS pattern:** none.
- **Category:** Fault tolerance.
- **Verification tier:** Invariant.
- **Ongoing condition:** the device is unavailable, and the actor keeps trying to connect, waiting 0.5, 1, 2, 4 and then 5 s between attempts.
- **Eventually:** once the device answers again, the actor connects to it, with nothing to restart; an outage of up to 10 s does not trip the device's watchdog, so it comes back as it was left.
- **Verified by:** `a_lost_device_is_unavailable_without_readings_until_it_is_connected_again`, `attempts_to_connect_back_off_and_show_time_passing_until_the_device_returns` in `crates/lab-gateway/tests/device_actor.rs`.
