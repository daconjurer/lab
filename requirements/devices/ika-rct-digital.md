<!-- Generated from ika_rct_digital.trlc by `just requirements`; do not edit. -->

# IKA RCT digital

What the IKA RCT digital hotplate stirrer does for the lab, through two types in `lab-drivers`, module `ika::rct_digital`: `RctDigitalDeviceClient`, one method per NAMUR command, and `RctDigitalDriver`, the lab capabilities on it.
The commands and their ranges come from the device's spec, `lab_device_specs::ika::rct_digital`, which cites the manual.

Tests:

- `crates/lab-drivers/tests/ika_rct_digital_sim.rs`: the client and the driver against the simulated RCT digital, every command and every fault kind.
- `crates/lab-drivers/tests/ika_rct_digital.rs`: every command's exact wire bytes against a scripted device.
- `crates/lab-drivers/tests/ika_rct_digital_conformance.rs`: the capability traits' contracts, which are not restated here, and the watchdog's safety requirement.

<a id="ika_rct_digital.reads"></a>
## ika_rct_digital.reads: reads return what the device holds

- **Shape:** Operation contract.
- **EARS pattern:** Event-driven.
- **Requirement:** Given the device in a known state, when each read is sent (`name`, `medium_temperature`, `plate_temperature`, `speed`, `temperature_setpoint`, `speed_setpoint`), then the client returns the value the device holds, in the device's units.
- **Stands alone:** the RCT digital's own command set.
- **Verified by:** `every_command_has_its_wire_bytes_and_reads_parse` in `crates/lab-drivers/tests/ika_rct_digital.rs`; `reads_return_what_the_device_holds`, `a_reply_within_the_timeout_is_read` in `crates/lab-drivers/tests/ika_rct_digital_sim.rs`.

<a id="ika_rct_digital.writes"></a>
## ika_rct_digital.writes: writes reach the device

- **Shape:** Operation contract.
- **EARS pattern:** Event-driven.
- **Requirement:** When each write is sent (`set_temperature_setpoint`, `set_speed_setpoint`, `start_heating`, `stop_heating`, `start_stirring`, `stop_stirring`, `set_mode_a`, `arm_watchdog`), then the device applies it as the spec says.
- **Stands alone:** the RCT digital's own command set.
- **Verified by:** `every_command_has_its_wire_bytes_and_reads_parse` in `crates/lab-drivers/tests/ika_rct_digital.rs`; `writes_reach_the_device` in `crates/lab-drivers/tests/ika_rct_digital_sim.rs`.

<a id="ika_rct_digital.out_of_range"></a>
## ika_rct_digital.out_of_range: an argument outside the spec's range is refused

- **Shape:** Operation contract.
- **EARS pattern:** Unwanted behaviour.
- **Requirement:** If a write's argument is outside the spec's range, then the client refuses it with `OutOfRange`, and nothing is sent.
- **Stands alone:** the RCT digital's own command set.
- **Verified by:** `out_of_range_arguments_send_nothing` in `crates/lab-drivers/tests/ika_rct_digital.rs`.

<a id="ika_rct_digital.watchdog_echo"></a>
## ika_rct_digital.watchdog_echo: arming the watchdog checks the device's echo

- **Shape:** Operation contract.
- **EARS pattern:** Unwanted behaviour.
- **Requirement:** If the device's echo of `arm_watchdog` does not carry the time sent, then the call fails with `Malformed`.
- **Stands alone:** the RCT digital echoes its watchdog command, unlike its other writes.
- **Verified by:** `the_watchdog_echo_must_carry_the_time` in `crates/lab-drivers/tests/ika_rct_digital.rs`.

<a id="ika_rct_digital.faults"></a>
## ika_rct_digital.faults: the transport's failures reach the caller unchanged

- **Shape:** Operation contract.
- **EARS pattern:** Unwanted behaviour.
- **Requirement:** If the transport fails a request, then the client fails the call with `Transport`, carrying the transport's error unchanged.
- **Refines:** [`line_transport.fails_in_time`](../transports/line.md#line_transport.fails_in_time), [`line_transport.refuses_after_close`](../transports/line.md#line_transport.refuses_after_close), [`line_transport.junk_reply`](../transports/line.md#line_transport.junk_reply).
- **Verified by:** `unreadable_replies_are_malformed_and_transport_errors_surface` in `crates/lab-drivers/tests/ika_rct_digital.rs`; `a_dropped_connection_fails_the_call_and_a_new_one_works`, `no_reply_times_out_and_a_new_connection_works`, `a_reply_after_the_timeout_times_out_and_a_new_connection_works`, `a_junk_reply_is_malformed_and_the_connection_carries_on`, `an_offline_device_refuses_connections_until_it_is_back`, `arming_the_watchdog_fails_on_no_reply_and_on_a_junk_reply` in `crates/lab-drivers/tests/ika_rct_digital_sim.rs`.

<a id="ika_rct_digital.calls_end"></a>
## ika_rct_digital.calls_end: every call ends within the timeout when the device goes silent

- **Shape:** Operation contract.
- **EARS pattern:** Unwanted behaviour.
- **Requirement:** If the device stops answering, then every call through the capabilities ends within the transport's timeout: its first request without a reply fails with `Timeout` and closes the connection, and every later one fails at once.
  A call that waits on a reply fails with `CapabilityError::Unavailable`, and a stop, which waits on none, returns once it is sent ([`ika_rct_digital.unconfirmed_write`](#ika_rct_digital.unconfirmed_write)).
  It is the bound the gateway's `Driver` contract asks of a driver.
- **Refines:** [`line_transport.fails_in_time`](../transports/line.md#line_transport.fails_in_time), [`line_transport.closes_on_failure`](../transports/line.md#line_transport.closes_on_failure), [`line_transport.refuses_after_close`](../transports/line.md#line_transport.refuses_after_close).
- **Verified by:** `every_call_on_a_silent_device_ends_within_the_timeout` in `crates/lab-drivers/tests/ika_rct_digital_sim.rs`.

<a id="ika_rct_digital.new_connection"></a>
## ika_rct_digital.new_connection: after a fault, a new client works

- **Shape:** Liveness/Procedural.
- **EARS pattern:** none.
- **Ongoing condition:** a fault failed a call, and the fault has ended.
- **Eventually:** a new client connects and works, even while the owner still holds the old one: the client keeps no state of its own.
- **Refines:** [`line_transport.closes_on_failure`](../transports/line.md#line_transport.closes_on_failure), [`line_transport.reconnect`](../transports/line.md#line_transport.reconnect).
- **Verified by:** `a_dropped_connection_fails_the_call_and_a_new_one_works`, `no_reply_times_out_and_a_new_connection_works`, `a_reply_after_the_timeout_times_out_and_a_new_connection_works`, `an_offline_device_refuses_connections_until_it_is_back` in `crates/lab-drivers/tests/ika_rct_digital_sim.rs`.

<a id="ika_rct_digital.unconfirmed_write"></a>
## ika_rct_digital.unconfirmed_write: the client's writes are sent, not confirmed

- **Shape:** Operation contract.
- **EARS pattern:** Unwanted behaviour.
- **Requirement:** Every write but `arm_watchdog` returns once it is sent; `arm_watchdog` waits for the device's echo.
- **Relies on:** [`namur.no_write_reply`](../protocols/namur.md#namur.no_write_reply).
- **Verified by:** `a_write_the_device_never_gets_still_succeeds`, `a_write_on_a_dropped_connection_succeeds_and_the_next_request_fails` in `crates/lab-drivers/tests/ika_rct_digital_sim.rs`.

<a id="ika_rct_digital.temperature_held"></a>
## ika_rct_digital.temperature_held: a target temperature is set only if the device holds it

- **Shape:** Operation contract.
- **EARS pattern:** Complex.
- **Requirement:** When a target temperature is set through the capabilities, then the driver reads the setpoint back before it starts heating, and returns Ok only if the device holds the target.
  If the device does not hold it, then the call fails with `CapabilityError::Device`, and the driver sends nothing more: heating that was off stays off, and heating that was on carries on at the target the device holds.
- **Relies on:** [`namur.no_write_reply`](../protocols/namur.md#namur.no_write_reply).
- **Verified by:** `a_temperature_the_device_did_not_take_fails_and_changes_nothing` in `crates/lab-drivers/tests/ika_rct_digital_sim.rs`.

<a id="ika_rct_digital.speed_held"></a>
## ika_rct_digital.speed_held: a target speed is set only if the device holds it

- **Shape:** Operation contract.
- **EARS pattern:** Complex.
- **Requirement:** When a target speed is set through the capabilities, then the driver reads the setpoint back before it starts stirring, and returns Ok only if the device holds the target.
  If the device does not hold it, then the call fails with `CapabilityError::Device`, and the driver sends nothing more: stirring that was off stays off, and stirring that was on carries on at the speed the device holds.
- **Relies on:** [`namur.no_write_reply`](../protocols/namur.md#namur.no_write_reply).
- **Verified by:** `a_speed_the_device_did_not_take_fails_and_changes_nothing` in `crates/lab-drivers/tests/ika_rct_digital_sim.rs`.

<a id="ika_rct_digital.watchdog_trips"></a>
## ika_rct_digital.watchdog_trips: the device stops when the host goes silent

- **Shape:** Operation contract.
- **EARS pattern:** Complex.
- **Category:** Safety.
- **Verification tier:** Invariant.
- **Requirement:** While the watchdog is armed, if the host sends nothing for longer than the armed timeout, then the device stops heating and stirring.
  While the host re-arms it within the timeout, it does not trip.
  A timeout outside the spec's range is refused, and nothing is sent.
- **Relies on:** [`ika_rct_digital.watchdog_stops`](#ika_rct_digital.watchdog_stops).
- **Verified by:** `watchdog_conforms` in `crates/lab-drivers/tests/ika_rct_digital_conformance.rs`.

<a id="ika_rct_digital.watchdog_stops"></a>
## ika_rct_digital.watchdog_stops: the device's watchdog stops heating and stirring

- **Kind:** assumption about the device or its protocol.
- **Assumption:** Armed with `OUT_WD1@m`, the device switches heating and stirring off and shows error 2 when no command arrives for `m` seconds.
- **Relied on by:** [`ika_rct_digital.watchdog_trips`](#ika_rct_digital.watchdog_trips).
- **Verified by:** review: checked against the operating instructions, section Interfaces and outputs; the simulator models it.

<a id="ika_rct_digital.start_unconfirmed"></a>
## ika_rct_digital.start_unconfirmed: a caller reads back whether heating or stirring started

- **Kind:** assumption of use, on whoever calls the driver.
- **Assumption:** The driver cannot confirm that a start or a stop of heating or stirring took effect ([`namur.no_status`](../protocols/namur.md#namur.no_status)), so a caller that needs to know reads the temperature or the speed over time.
- **Verified by:** review: checked where the gateway starts heating or stirring.

<a id="ika_rct_digital.failed_change"></a>
## ika_rct_digital.failed_change: a caller acts on a failed setpoint change

- **Kind:** assumption of use, on whoever calls the driver.
- **Assumption:** A caller whose setpoint change fails stops heating or stirring, or applies its safe state, if running on at the target the device still holds is unsafe.
- **Verified by:** review: checked where the gateway applies a run's safe state.
