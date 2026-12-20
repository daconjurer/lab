<!-- Generated from ika_rct_digital.trlc by `just requirements`; do not edit. -->

# IKA RCT digital

What the IKA RCT digital hotplate stirrer does for the lab, through its driver: `RctDigitalClient`, one method per NAMUR command, and `RctDigital`, the lab capabilities on it (`lab-drivers`, module `ika::rct_digital`).
The commands and their ranges come from the device's spec, `lab_device_specs::ika::rct_digital`, which cites the manual.

Tests:

- `crates/lab-drivers/tests/ika_rct_digital_sim.rs`: the client and the driver against the simulated RCT digital, every command and every fault kind.
- `crates/lab-drivers/tests/ika_rct_digital.rs`: every command's exact wire bytes against a scripted device.
- `crates/lab-drivers/tests/ika_rct_digital_conformance.rs`: the capability traits' contracts, which are not restated here.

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
- **Requirement:** When each write is sent (`set_temperature_setpoint`, `set_speed_setpoint`, `start_heating`, `stop_heating`, `start_stirring`, `stop_stirring`, `set_mode_a`, `arm_watchdog`), then the device applies it as the spec says, and `arm_watchdog` checks that the device's echo carries its time.
  An argument outside the spec's range is refused, and nothing is sent.
- **Stands alone:** the RCT digital's own command set.
- **Verified by:** `every_command_has_its_wire_bytes_and_reads_parse`, `out_of_range_arguments_send_nothing`, `the_watchdog_echo_must_carry_the_time` in `crates/lab-drivers/tests/ika_rct_digital.rs`; `writes_reach_the_device` in `crates/lab-drivers/tests/ika_rct_digital_sim.rs`.

<a id="ika_rct_digital.faults"></a>
## ika_rct_digital.faults: the transport's failures reach the caller unchanged

- **Shape:** Operation contract.
- **EARS pattern:** Unwanted behaviour.
- **Requirement:** If the transport fails a request, then the client fails the call with `Transport`, carrying the transport's error unchanged, and keeps no state of its own, so a new connection works as the transport promises.
- **Refines:** [`line_transport.lost_link`](../transports/line.md#line_transport.lost_link), [`line_transport.junk_reply`](../transports/line.md#line_transport.junk_reply), [`line_transport.reconnect`](../transports/line.md#line_transport.reconnect).
- **Verified by:** `unreadable_replies_are_malformed_and_transport_errors_surface` in `crates/lab-drivers/tests/ika_rct_digital.rs`; `a_dropped_connection_fails_the_call_and_a_new_one_works`, `no_reply_times_out_and_a_new_connection_works`, `a_reply_after_the_timeout_times_out_and_a_new_connection_works`, `a_junk_reply_is_malformed_and_the_connection_carries_on`, `an_offline_device_refuses_connections_until_it_is_back`, `arming_the_watchdog_fails_on_no_reply_and_on_a_junk_reply` in `crates/lab-drivers/tests/ika_rct_digital_sim.rs`.

<a id="ika_rct_digital.unconfirmed_write"></a>
## ika_rct_digital.unconfirmed_write: the client's writes are sent, not confirmed

- **Shape:** Operation contract.
- **EARS pattern:** Unwanted behaviour.
- **Requirement:** Every write but `arm_watchdog` returns once it is sent; `arm_watchdog` waits for the device's echo.
- **Refines:** [`namur.unconfirmed_write`](../protocols/namur.md#namur.unconfirmed_write).
- **Verified by:** `a_write_the_device_never_gets_still_succeeds`, `a_write_on_a_dropped_connection_succeeds_and_the_next_request_fails` in `crates/lab-drivers/tests/ika_rct_digital_sim.rs`.

<a id="ika_rct_digital.setpoint_held"></a>
## ika_rct_digital.setpoint_held: a target is set only if the device holds it

- **Shape:** Operation contract.
- **EARS pattern:** Complex.
- **Requirement:** When a target temperature or speed is set through the capabilities, then the driver reads the setpoint back before it starts heating or stirring, and returns Ok only if the device holds the target.
  If the device does not hold it, then the call fails with `CapabilityError::Device`, and heating or stirring is not started.
- **Refines:** [`namur.unconfirmed_write`](../protocols/namur.md#namur.unconfirmed_write).
- **Verified by:** `a_setpoint_the_device_did_not_take_fails_and_starts_nothing` in `crates/lab-drivers/tests/ika_rct_digital_sim.rs`.

<a id="ika_rct_digital.start_unconfirmed"></a>
## ika_rct_digital.start_unconfirmed: starting and stopping cannot be confirmed

- **Shape:** Stated limit.
- **EARS pattern:** none.
- **Category:** Maintainability.
- **Verification tier:** Review.
- **Requirement:** The driver cannot confirm that a start or a stop of heating or stirring took effect; a caller that needs to know reads the temperature or the speed over time.
- **Refines:** [`namur.no_status`](../protocols/namur.md#namur.no_status).
- **Verified by:** review: a stated limit of the protocol, reviewed with [`namur.no_status`](../protocols/namur.md#namur.no_status).
