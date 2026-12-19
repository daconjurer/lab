<!-- Generated from device_actor.trlc by `just requirements`; do not edit. -->

# Device actor

What the gateway promises whoever commands a device through it, whatever the device: the device actor in `lab-gateway`, module `cell::actor`, which owns a device's driver, and the `DeviceHandle` that reaches it.
These promises sit above any one device, so they refine nothing.

Tests:

- `crates/lab-gateway/tests/device_actor.rs`: the actor and its handle over a scripted driver, on a virtual clock.
- `crates/lab-gateway/tests/ika_rct_digital.rs`: the gateway running a simulated RCT digital.

<a id="device_actor.whole_requests"></a>
## device_actor.whole_requests: a request reaches the device whole, one at a time

- **Shape:** State invariant.
- **EARS pattern:** Ubiquitous.
- **Requirement:** The actor carries out the requests of every caller one at a time, each to its end even if its caller stops waiting, so the commands of one request are never interleaved with another's, nor with a poll's.
- **Verified by:** `a_request_that_started_runs_whole_without_its_caller` in `crates/lab-gateway/tests/device_actor.rs`; `a_command_is_never_interleaved_with_another_callers_or_a_poll` in `crates/lab-gateway/tests/ika_rct_digital.rs`.

<a id="device_actor.withdrawn_request"></a>
## device_actor.withdrawn_request: a request given up before it starts never reaches the device

- **Shape:** Operation contract.
- **EARS pattern:** Unwanted behaviour.
- **Requirement:** If a caller stops waiting before its request starts, then the actor drops the request and sends nothing for it, so a command cannot land after its caller has moved on.
- **Verified by:** `a_request_withdrawn_before_it_starts_never_reaches_the_device` in `crates/lab-gateway/tests/device_actor.rs`.

<a id="device_actor.connect"></a>
## device_actor.connect: a device is connected only once it answers, set up and watched

- **Shape:** Operation contract.
- **EARS pattern:** Event-driven.
- **Requirement:** When a connection opens, then the actor sends the device's setup, arms its comms watchdog and reads its state back, in that order, and only then publishes the device as connected, with those readings, and serves requests.
- **Verified by:** `connecting_arms_the_watchdog_and_publishes_the_readings` in `crates/lab-gateway/tests/device_actor.rs`; `connecting_sets_the_device_up_and_reads_it_back` in `crates/lab-gateway/tests/ika_rct_digital.rs`.

<a id="device_actor.state"></a>
## device_actor.state: the published state never passes an old reading for a current one

- **Shape:** Operation contract.
- **EARS pattern:** State-driven.
- **Requirement:** While the device is connected, the actor reads its state 1 s after the last reading, delayed by at most the request under way and the watchdog's arming, and publishes it with its time.
  While the device is recovering, the last readings stay with the time they were taken.
- **Invariant:** an unavailable device is published without readings.
- **Verified by:** `while_recovering_the_readings_stay_and_commands_wait`, `waiting_requests_are_refused_when_the_window_ends_even_during_an_attempt`, `a_flood_of_requests_holds_up_neither_the_watchdog_nor_the_polls` in `crates/lab-gateway/tests/device_actor.rs`.

<a id="device_actor.watchdog"></a>
## device_actor.watchdog: the device's watchdog stays armed while the actor runs, and trips when it stops

- **Shape:** Operation contract.
- **EARS pattern:** State-driven.
- **Category:** Fault tolerance.
- **Verification tier:** Invariant.
- **Requirement:** While the device is connected, the actor arms its comms watchdog for 30 s every 5 s, delayed by at most the request or the reading under way, however many requests wait, and again after 1 s if the device's answer made no sense.
  If the actor stops, then a device with a watchdog goes to its own safe state within 30 s of the last arming.
- **Verified by:** `a_garbled_watchdog_echo_is_armed_again_soon`, `a_flood_of_requests_holds_up_neither_the_watchdog_nor_the_polls` in `crates/lab-gateway/tests/device_actor.rs`; `without_its_actor_a_heating_device_goes_to_its_safe_state` in `crates/lab-gateway/tests/ika_rct_digital.rs`.

<a id="device_actor.short_fault"></a>
## device_actor.short_fault: a short fault is ridden out

- **Shape:** Operation contract.
- **EARS pattern:** Complex.
- **Category:** Fault tolerance.
- **Verification tier:** Invariant.
- **Requirement:** While the device is recovering, which lasts at most 5 s from when the actor found it lost, requests wait.
  If the actor reconnects in that time, then it serves them, and asks the read it was interrupted in again, once; a read that loses the device a second time fails with CapabilityError::Unavailable.
- **Verified by:** `a_read_in_flight_is_asked_again_after_a_short_fault`, `a_read_that_loses_the_device_twice_fails`, `while_recovering_the_readings_stay_and_commands_wait` in `crates/lab-gateway/tests/device_actor.rs`; `a_dropped_connection_is_ridden_out`, `a_lost_reply_is_ridden_out` in `crates/lab-gateway/tests/ika_rct_digital.rs`.

<a id="device_actor.command_not_resent"></a>
## device_actor.command_not_resent: an interrupted command fails and is never sent again

- **Shape:** Operation contract.
- **EARS pattern:** Unwanted behaviour.
- **Category:** Fault tolerance.
- **Verification tier:** Invariant.
- **Requirement:** If the device stops answering during a command, then the command fails at once with CapabilityError::Unavailable, its outcome unknown, and the actor never sends it again: sending it again is the caller's decision, to make and to record.
- **Verified by:** `a_command_in_flight_fails_at_once_and_is_never_sent_again` in `crates/lab-gateway/tests/device_actor.rs`.

<a id="device_actor.refusal"></a>
## device_actor.refusal: without the device, requests are refused rather than kept

- **Shape:** Operation contract.
- **EARS pattern:** Unwanted behaviour.
- **Category:** Fault tolerance.
- **Verification tier:** Invariant.
- **Requirement:** If the actor has not reconnected 5 s after it found the device lost, even in the middle of an attempt, then it publishes the device as unavailable and refuses every waiting request with CapabilityError::Unavailable, and every later one at once, until the device is back.
- **Invariant:** no request waits more than 5 s for a lost device to come back.
- **Verified by:** `waiting_requests_are_refused_when_the_window_ends_even_during_an_attempt`, `while_unavailable_requests_fail_at_once` in `crates/lab-gateway/tests/device_actor.rs`; `an_offline_device_becomes_unavailable_and_comes_back`, `a_silent_device_becomes_unavailable_and_comes_back` in `crates/lab-gateway/tests/ika_rct_digital.rs`.

<a id="device_actor.garbled_replies"></a>
## device_actor.garbled_replies: replies that make no sense cost the connection only when they persist

- **Shape:** Operation contract.
- **EARS pattern:** Unwanted behaviour.
- **Category:** Fault tolerance.
- **Verification tier:** Invariant.
- **Requirement:** If a reading of the state fails because a reply makes no sense, then the actor keeps the connection; if three in a row do, then it drops the connection and recovers the device as if it had stopped answering.
- **Verified by:** `one_garbled_poll_is_ridden_out_and_three_in_a_row_drop_the_connection` in `crates/lab-gateway/tests/device_actor.rs`; `garbage_once_keeps_the_connection_and_garbage_for_long_drops_it` in `crates/lab-gateway/tests/ika_rct_digital.rs`.

<a id="device_actor.reconnect"></a>
## device_actor.reconnect: a device that comes back is connected again

- **Shape:** Liveness/Procedural.
- **EARS pattern:** none.
- **Category:** Fault tolerance.
- **Verification tier:** Invariant.
- **Ongoing condition:** the device is recovering or unavailable, and the actor keeps trying to connect, waiting 0.5, 1, 2, 4 and then 5 s between attempts.
- **Eventually:** once the device answers again, the actor connects to it and serves requests, with nothing to restart; an outage of up to 10 s does not trip the device's watchdog, so it comes back as it was left.
- **Verified by:** `attempts_to_connect_back_off_and_show_time_passing_until_the_device_returns` in `crates/lab-gateway/tests/device_actor.rs`; `an_offline_device_becomes_unavailable_and_comes_back`, `a_silent_device_becomes_unavailable_and_comes_back` in `crates/lab-gateway/tests/ika_rct_digital.rs`.

<a id="device_actor.panic"></a>
## device_actor.panic: a panic costs one request, not the device

- **Shape:** Operation contract.
- **EARS pattern:** Unwanted behaviour.
- **Category:** Fault tolerance.
- **Verification tier:** Invariant.
- **Requirement:** If the actor panics during a request, then that request fails with CapabilityError::Unavailable, the device is published as unavailable, and a new actor connects to it and serves the same handles.
- **Verified by:** `after_a_panic_the_same_handle_works_again` in `crates/lab-gateway/tests/device_actor.rs`.
