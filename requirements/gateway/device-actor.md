<!-- Generated from device_actor.trlc by `just requirements`; do not edit. -->

# Device actor

What the gateway promises whoever commands a device through it, whatever the device: the device actor in `lab-gateway`, module `actor`, which owns a device's driver, and the `DeviceHandle` that reaches it.
These promises sit above any one device, so they refine nothing.
Two contracts they rest on are traits' and sit outside these requirements, so they are named where they are used: `Driver`'s, that every call to a driver ends by itself within a bound its device's requirements state, and `CommsWatchdog`'s, that a device whose watchdog is not re-armed in time reaches its own safe state within the timeout plus `WATCHDOG_MARGIN`.
Comms-loss safety has two layers, and `device_actor.watchdog` and `device_actor.outage` serve the second.
While the gateway runs, it watches every device, and the run's safe policy decides, in context, what each one does when a device or the client is lost; that layer is planned in VS-735.
When the gateway itself is gone, only a device's own comms watchdog can act, with one fixed safe state, and the actor keeps it armed.
The actor also runs a device without a comms watchdog, which nothing makes safe once the gateway is gone, so no such device is plugged into a cell until the first layer exists; `spawn` takes a `Watchdog` or `None`, and the compiler accepts one only for a driver that implements `CommsWatchdog`.
The periods are the actor's settings, `WatchdogSettings` and `StateSettings`, which the cell's configuration sets for each device; the numbers below are the ones the tests run with, the gateway's usual 30 s watchdog armed every 5 s, a poll every second, and a 5 s recovery window.

Tests:

- `crates/lab-gateway/tests/device_actor.rs`: the actor and its handle over a scripted driver, on a virtual clock.
- `crates/lab-gateway/tests/ika_rct_digital.rs`: the gateway running a simulated RCT digital.

<a id="device_actor.connect"></a>
## device_actor.connect: a device is available only once it answers, set up and watched

- **Shape:** Operation contract.
- **EARS pattern:** Event-driven.
- **Requirement:** When a connection to the device opens, the actor sends the device's setup, arms its comms watchdog, if it has one, and reads its state back, in that order, and only then publishes the device as available, with those readings.
- **Verified by:** `connecting_arms_the_watchdog_and_publishes_the_readings`, `a_device_without_a_watchdog_is_polled_and_served_and_never_armed` in `crates/lab-gateway/tests/device_actor.rs`; `connecting_sets_the_device_up_and_reads_it_back` in `crates/lab-gateway/tests/ika_rct_digital.rs`.

<a id="device_actor.connect_fails"></a>
## device_actor.connect_fails: a device that fails to connect is never published as available

- **Shape:** Operation contract.
- **EARS pattern:** Unwanted behaviour.
- **Requirement:** If connecting, the setup, the arming of the watchdog or the first reading fails, then the device stays unavailable, and the actor tries again from connecting.
- **Verified by:** `a_device_that_fails_any_step_of_connecting_is_never_published_as_available` in `crates/lab-gateway/tests/device_actor.rs`.

<a id="device_actor.state"></a>
## device_actor.state: the published state never passes an old reading for a current one

- **Shape:** State invariant.
- **EARS pattern:** Ubiquitous.
- **Requirement:** Every state the actor publishes carries the time its readings were taken: a recovering device keeps its last readings, with the time they were taken, and an unavailable device has none.
- **Verified by:** `connecting_arms_the_watchdog_and_publishes_the_readings`, `the_watchdog_is_armed_for_30_s_every_5_s_and_the_state_read_every_second`, `a_lost_device_is_unavailable_without_readings_until_it_is_available_again`, `while_recovering_the_readings_stay_and_commands_wait`, `waiting_requests_are_refused_when_the_window_ends_even_during_an_attempt` in `crates/lab-gateway/tests/device_actor.rs`.

<a id="device_actor.poll"></a>
## device_actor.poll: an available device is read at its poll period

- **Shape:** Operation contract.
- **EARS pattern:** State-driven.
- **Requirement:** While the device is available, the actor reads its state its poll period (1 s) after the last reading ended, delayed by at most the request and the arming of the watchdog under way, however many requests wait, and publishes it.
  The delay is bounded because each of those ends by itself, by `Driver`'s contract.
- **Verified by:** `the_watchdog_is_armed_for_30_s_every_5_s_and_the_state_read_every_second`, `the_watchdog_and_the_polls_keep_to_the_settings_they_are_given`, `a_device_without_a_watchdog_is_polled_and_served_and_never_armed`, `a_flood_of_requests_holds_up_neither_the_watchdog_nor_the_polls` in `crates/lab-gateway/tests/device_actor.rs`.

<a id="device_actor.watchdog"></a>
## device_actor.watchdog: a device with a comms watchdog is never left unwatched for longer than its timeout

- **Shape:** Operation contract.
- **EARS pattern:** State-driven.
- **Category:** Safety.
- **Verification tier:** Invariant.
- **Requirement:** While a device with a comms watchdog is available, the actor arms the watchdog for its settings' timeout (30 s) on connecting, and again every refresh (5 s), delayed by at most the request or the reading under way, however many requests wait.
  So when the actor stops, the device reaches its own safe state within the timeout of the last arming plus `WATCHDOG_MARGIN`, by `CommsWatchdog`'s contract.
- **Verified by:** `the_watchdog_is_armed_for_30_s_every_5_s_and_the_state_read_every_second`, `the_watchdog_and_the_polls_keep_to_the_settings_they_are_given`, `a_flood_of_requests_holds_up_neither_the_watchdog_nor_the_polls` in `crates/lab-gateway/tests/device_actor.rs`; `without_its_actor_a_heating_device_goes_to_its_safe_state` in `crates/lab-gateway/tests/ika_rct_digital.rs`.

<a id="device_actor.no_watchdog"></a>
## device_actor.no_watchdog: a device without a comms watchdog is run as any other, and never armed

- **Shape:** Operation contract.
- **EARS pattern:** State-driven.
- **Requirement:** While the actor runs a device without a comms watchdog, it connects, polls, serves and reconnects to it as to any other, and never arms a watchdog.
- **Verified by:** `a_device_without_a_watchdog_is_polled_and_served_and_never_armed` in `crates/lab-gateway/tests/device_actor.rs`.

<a id="device_actor.reconnect"></a>
## device_actor.reconnect: a device that comes back is available again

- **Shape:** Liveness/Procedural.
- **EARS pattern:** none.
- **Ongoing condition:** the device is recovering or unavailable, and the actor keeps trying to connect to it.
- **Eventually:** once the device answers again, the actor connects to it ([`device_actor.connect`](#device_actor.connect)) and serves requests, however long it was gone.
- **Verified by:** `a_device_without_a_watchdog_is_polled_and_served_and_never_armed`, `a_lost_device_is_unavailable_without_readings_until_it_is_available_again`, `attempts_to_connect_back_off_and_show_time_passing_until_the_device_returns` in `crates/lab-gateway/tests/device_actor.rs`; `an_offline_device_becomes_unavailable_and_comes_back`, `a_silent_device_becomes_unavailable_and_comes_back` in `crates/lab-gateway/tests/ika_rct_digital.rs`.

<a id="device_actor.backoff"></a>
## device_actor.backoff: attempts to connect back off, and the state shows time passing

- **Shape:** Operation contract.
- **EARS pattern:** State-driven.
- **Requirement:** While the device is recovering or unavailable, the actor tries to connect at once at startup, then waits 0.5, 1, 2, 4 and then 5 s between attempts, and publishes the device as unavailable again at each failed attempt.
- **Verified by:** `attempts_to_connect_back_off_and_show_time_passing_until_the_device_returns` in `crates/lab-gateway/tests/device_actor.rs`.

<a id="device_actor.outage"></a>
## device_actor.outage: a 10 s outage does not trip the device's watchdog

- **Shape:** Operation contract.
- **EARS pattern:** Unwanted behaviour.
- **Category:** Safety.
- **Verification tier:** Invariant.
- **Requirement:** If the device stops answering for up to 10 s, then, with a 30 s timeout armed every 5 s, the actor arms its watchdog again within 30 s of the last arming, so the watchdog does not trip.
  The bound holds while each attempt to connect ends within 5 s, by `Driver`'s contract; for other settings, the relation between the outage, the timeout and the refresh is for the configuration's validation to check.
- **Verified by:** `a_10_s_outage_keeps_the_watchdog_armed_within_30_s` in `crates/lab-gateway/tests/device_actor.rs`; `an_offline_device_becomes_unavailable_and_comes_back`, `a_silent_device_becomes_unavailable_and_comes_back` in `crates/lab-gateway/tests/ika_rct_digital.rs`.

<a id="device_actor.watchdog_ran_out"></a>
## device_actor.watchdog_ran_out: a device left unwatched for its watchdog's timeout needs a person's confirmation

- **Shape:** Operation contract.
- **EARS pattern:** Unwanted behaviour.
- **Category:** Safety.
- **Verification tier:** Invariant.
- **Requirement:** If the settings' timeout (30 s), in whole seconds, has passed since the actor sent the last arming of the watchdog that the device answered, then the device needs confirmation from the next time that the device answers an arming, well or not, an attempt to connect to it fails, or a request that starts it arrives, whether or not the connection was lost, and before a reconnected device is published as available.
  A shorter time leaves it as it was, and so does a panic of the actor.
  The timeout is cut to whole seconds since a device may round it down, by `CommsWatchdog`'s contract.
- **Verified by:** `a_device_back_after_its_watchdog_s_timeout_is_not_started_until_a_person_confirms_it`, `a_device_back_before_its_watchdog_s_timeout_is_started_at_once`, `a_connected_device_whose_armings_fail_past_the_timeout_is_not_started`, `a_fractional_timeout_is_taken_as_the_whole_seconds_a_device_may_round_it_to`, `a_confirmation_from_before_the_watchdog_ran_out_does_not_count`, `a_connected_device_whose_armings_fail_past_the_timeout_shows_that_it_needs_confirmation`, `an_outage_past_the_watchdog_s_timeout_shows_that_the_device_needs_confirmation` in `crates/lab-gateway/tests/device_actor.rs`; `an_outage_that_trips_the_watchdog_is_noticed_although_the_device_cannot_report_it` in `crates/lab-gateway/tests/ika_rct_digital.rs`.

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

<a id="device_actor.command_not_resent"></a>
## device_actor.command_not_resent: an interrupted command fails and is never sent again

- **Shape:** Operation contract.
- **EARS pattern:** Unwanted behaviour.
- **Category:** Fault tolerance.
- **Verification tier:** Invariant.
- **Requirement:** If the device stops answering during a command, then the command fails with `CapabilityError::Unavailable` as soon as the driver's call ends, by `Driver`'s contract, its outcome unknown, and the actor never sends it again: sending it again is the caller's decision, to make and to record.
- **Verified by:** `a_command_in_flight_fails_at_once_and_is_never_sent_again` in `crates/lab-gateway/tests/device_actor.rs`.

<a id="device_actor.refusal"></a>
## device_actor.refusal: no request waits longer than the recovery window for a lost device

- **Shape:** Operation contract.
- **EARS pattern:** Unwanted behaviour.
- **Category:** Fault tolerance.
- **Verification tier:** Invariant.
- **Requirement:** If the actor has not reconnected its recovery window (5 s) after it found the device lost, even in the middle of an attempt to connect, then it publishes the device as unavailable and refuses every waiting request with `CapabilityError::Unavailable`.
- **Verified by:** `waiting_requests_are_refused_when_the_window_ends_even_during_an_attempt` in `crates/lab-gateway/tests/device_actor.rs`; `an_offline_device_becomes_unavailable_and_comes_back`, `a_silent_device_becomes_unavailable_and_comes_back` in `crates/lab-gateway/tests/ika_rct_digital.rs`.

<a id="device_actor.refused"></a>
## device_actor.refused: an unavailable device refuses requests at once

- **Shape:** Operation contract.
- **EARS pattern:** State-driven.
- **Category:** Fault tolerance.
- **Verification tier:** Invariant.
- **Requirement:** While the device is unavailable, whether the actor has yet to connect to it for the first time or its recovery window has ended, every request fails at once with `CapabilityError::Unavailable` and sends nothing to the device.
- **Verified by:** `while_unavailable_requests_fail_at_once` in `crates/lab-gateway/tests/device_actor.rs`; `an_offline_device_becomes_unavailable_and_comes_back`, `a_silent_device_becomes_unavailable_and_comes_back` in `crates/lab-gateway/tests/ika_rct_digital.rs`.

<a id="device_actor.served"></a>
## device_actor.served: an available device carries out requests

- **Shape:** Operation contract.
- **EARS pattern:** State-driven.
- **Requirement:** While the device is available, the actor carries out every request it receives on the device, except the starts that [`device_actor.start_refused`](#device_actor.start_refused) refuses, and answers it with the driver's result.
- **Verified by:** `requests_reach_the_device_and_are_answered` in `crates/lab-gateway/tests/device_actor.rs`.

<a id="device_actor.confirmed_at_start"></a>
## device_actor.confirmed_at_start: every device needs a person's confirmation when the gateway starts

- **Shape:** Operation contract.
- **EARS pattern:** Event-driven.
- **Category:** Safety.
- **Verification tier:** Invariant.
- **Requirement:** When the gateway starts, every device, with or without a comms watchdog, is published as needing confirmation.
- **Verified by:** `a_device_is_not_started_until_a_person_confirms_it`, `a_device_without_a_watchdog_is_not_started_until_a_person_confirms_it` in `crates/lab-gateway/tests/device_actor.rs`.

<a id="device_actor.start_refused"></a>
## device_actor.start_refused: a device that needs confirmation is not started

- **Shape:** Operation contract.
- **EARS pattern:** State-driven.
- **Category:** Safety.
- **Verification tier:** Invariant.
- **Requirement:** While the device is available and needs confirmation, every request that starts heating or stirring fails with `CapabilityError::NeedsConfirmation` and sends nothing to the device, and the actor still carries out reads and the requests that stop heating and stirring.
- **Verified by:** `a_device_is_not_started_until_a_person_confirms_it`, `a_device_without_a_watchdog_is_not_started_until_a_person_confirms_it`, `a_device_back_after_its_watchdog_s_timeout_is_not_started_until_a_person_confirms_it`, `a_connected_device_whose_armings_fail_past_the_timeout_is_not_started` in `crates/lab-gateway/tests/device_actor.rs`; `an_outage_that_trips_the_watchdog_is_noticed_although_the_device_cannot_report_it` in `crates/lab-gateway/tests/ika_rct_digital.rs`.

<a id="device_actor.confirmed"></a>
## device_actor.confirmed: only a person's confirmation lets a device be started

- **Shape:** Operation contract.
- **EARS pattern:** Event-driven.
- **Category:** Safety.
- **Verification tier:** Invariant.
- **Requirement:** When a person's confirmation that the device is safe arrives while it is available, the actor publishes it as no longer needing confirmation, and carries out the starts that follow; while the device is unavailable, the confirmation fails with `CapabilityError::Unavailable` and changes nothing.
  So does one given before the actor last found that the watchdog's timeout may have passed ([`device_actor.watchdog_ran_out`](#device_actor.watchdog_ran_out)), or while it still has, since the person cannot have checked the device after that.
  Reconnecting never confirms a device.
  That a person at the device can clear a trip, by the manual's general error procedure (switch off, fix, switch on), is assumed: the manual does not say how Er02 is cleared, and it has not been checked on a real device.
- **Verified by:** `a_device_is_not_started_until_a_person_confirms_it`, `a_device_without_a_watchdog_is_not_started_until_a_person_confirms_it`, `reconnecting_does_not_confirm_a_device`, `an_unavailable_device_cannot_be_confirmed`, `a_device_back_after_its_watchdog_s_timeout_is_not_started_until_a_person_confirms_it`, `a_confirmation_from_before_the_watchdog_ran_out_does_not_count` in `crates/lab-gateway/tests/device_actor.rs`.

<a id="device_actor.lost"></a>
## device_actor.lost: a device that stops answering is recovering, not available

- **Shape:** Operation contract.
- **EARS pattern:** Unwanted behaviour.
- **Category:** Fault tolerance.
- **Verification tier:** Invariant.
- **Requirement:** If a call to the driver fails with `CapabilityError::Unavailable` while the device is available, then the actor drops the connection, publishes the device as recovering, and opens its recovery window.
- **Verified by:** `while_recovering_the_readings_stay_and_commands_wait`, `a_device_lost_on_any_call_is_recovering` in `crates/lab-gateway/tests/device_actor.rs`.

<a id="device_actor.recovering"></a>
## device_actor.recovering: requests wait out a short fault

- **Shape:** Operation contract.
- **EARS pattern:** State-driven.
- **Category:** Fault tolerance.
- **Verification tier:** Invariant.
- **Requirement:** While the device is recovering, which it is published as for at most its recovery window (5 s) from when the actor found it lost, requests wait, and once the actor reconnects in that time it serves them.
- **Verified by:** `while_recovering_the_readings_stay_and_commands_wait` in `crates/lab-gateway/tests/device_actor.rs`; `a_dropped_connection_is_ridden_out`, `a_lost_reply_is_ridden_out` in `crates/lab-gateway/tests/ika_rct_digital.rs`.

<a id="device_actor.read_retried"></a>
## device_actor.read_retried: a read cut off by a short fault is asked again, once

- **Shape:** Operation contract.
- **EARS pattern:** Unwanted behaviour.
- **Category:** Fault tolerance.
- **Verification tier:** Invariant.
- **Requirement:** If the device is lost during a read and the actor reconnects while it is recovering, then it asks the read again, once: a read that loses the device a second time fails with `CapabilityError::Unavailable`.
- **Verified by:** `a_read_in_flight_is_asked_again_after_a_short_fault`, `a_read_that_loses_the_device_twice_fails` in `crates/lab-gateway/tests/device_actor.rs`.

<a id="device_actor.garbled_replies"></a>
## device_actor.garbled_replies: replies that make no sense cost the connection only when they persist

- **Shape:** Operation contract.
- **EARS pattern:** Unwanted behaviour.
- **Category:** Fault tolerance.
- **Verification tier:** Invariant.
- **Requirement:** If a reading of the state fails because a reply makes no sense, then the actor keeps the connection; if three in a row do, then it drops the connection and recovers the device as if it had stopped answering ([`device_actor.lost`](#device_actor.lost)).
- **Verified by:** `one_garbled_poll_is_ridden_out_and_three_in_a_row_drop_the_connection` in `crates/lab-gateway/tests/device_actor.rs`; `garbage_once_keeps_the_connection_and_garbage_for_long_drops_it` in `crates/lab-gateway/tests/ika_rct_digital.rs`.

<a id="device_actor.garbled_echo"></a>
## device_actor.garbled_echo: a watchdog arming that makes no sense is tried again soon

- **Shape:** Operation contract.
- **EARS pattern:** Unwanted behaviour.
- **Category:** Safety.
- **Verification tier:** Invariant.
- **Requirement:** If the device's answer to an arming of its watchdog makes no sense, then the actor keeps the connection and arms the watchdog again its poll period (1 s) later, since the device may not have taken it.
- **Verified by:** `a_garbled_watchdog_echo_is_armed_again_soon` in `crates/lab-gateway/tests/device_actor.rs`.

<a id="device_actor.panic"></a>
## device_actor.panic: a panic costs at most one request, not the device

- **Shape:** Operation contract.
- **EARS pattern:** Unwanted behaviour.
- **Category:** Fault tolerance.
- **Verification tier:** Invariant.
- **Requirement:** If the actor panics, whatever its availability and during any call to the driver, then the request under way, if any, fails with `CapabilityError::Unavailable`, the device is published as unavailable, and a new actor connects to it and serves the same handles, needing a person's confirmation only if the last one did.
- **Verified by:** `a_panic_does_not_confirm_a_device`, `a_panic_outside_a_request_restarts_the_actor`, `after_a_panic_the_same_handle_works_again` in `crates/lab-gateway/tests/device_actor.rs`.

<a id="device_actor.stopped"></a>
## device_actor.stopped: a stopped actor leaves the device to its watchdog

- **Shape:** Operation contract.
- **EARS pattern:** Event-driven.
- **Category:** Safety.
- **Verification tier:** Invariant.
- **Requirement:** When the actor's task is dropped, whatever its availability, the actor sends the device nothing more and never connects to it again, so the device is left to its comms watchdog, if it has one.
- **Verified by:** `dropping_the_task_stops_the_actor` in `crates/lab-gateway/tests/device_actor.rs`.

<a id="device_actor.stopped_unavailable"></a>
## device_actor.stopped_unavailable: a device whose actor is stopped is never read as available

- **Shape:** Operation contract.
- **EARS pattern:** Event-driven.
- **Requirement:** When the actor's task is dropped, the device is published as unavailable, with no readings, for good, and every request through its handles fails with `CapabilityError::Unavailable`.
- **Verified by:** `dropping_the_task_stops_the_actor` in `crates/lab-gateway/tests/device_actor.rs`.
