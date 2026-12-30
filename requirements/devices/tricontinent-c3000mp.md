<!-- Generated from tricontinent_c3000mp.trlc by `just requirements`; do not edit. -->

# Tricontinent C3000MP

What the Tricontinent C3000MP syringe pump with its 6-way distribution valve does for the lab, through `C3000mpDeviceClient` in `lab-drivers`, module `tricontinent::c3000mp`: one method per DT command.
The commands and their ranges come from the device's spec, `lab_device_specs::tricontinent::c3000mp`, which cites the manual.
The client was never run against a real pump: what it takes from the manual about the pump's behaviour is recorded below and in `dt` as assumptions, which a test against the simulator cannot confirm.

Tests:

- `crates/lab-drivers/tests/tricontinent_c3000mp_sim.rs`: the client against the simulated pump, what each command does and every fault kind.
- `crates/lab-drivers/tests/tricontinent_c3000mp.rs`: every command's exact wire bytes, the errors and the malformed replies, against a scripted device.

<a id="tricontinent_c3000mp.reads"></a>
## tricontinent_c3000mp.reads: reads return what the pump holds

- **Shape:** Operation contract.
- **EARS pattern:** Event-driven.
- **Requirement:** Given the pump in a known state, when each read is sent (`status`, `position`, `port`, `initialised`, `firmware`, `configuration`), then the client returns the value the pump holds, in the pump's units.
- **Stands alone:** the C3000MP's own command set.
- **Verified by:** `every_pump_command_has_its_wire_bytes_and_reads_parse` in `crates/lab-drivers/tests/tricontinent_c3000mp.rs`; `reads_return_what_the_pump_holds` in `crates/lab-drivers/tests/tricontinent_c3000mp_sim.rs`.

<a id="tricontinent_c3000mp.writes"></a>
## tricontinent_c3000mp.writes: each command does its work on the pump

- **Shape:** Operation contract.
- **EARS pattern:** Event-driven.
- **Requirement:** When a command is sent to a pump that can run it, then the pump carries it out.
  `initialise` empties the syringe through the output port, and leaves the pump initialised with its valve at that port.
  `turn_clockwise` and `turn_counterclockwise` turn the valve that way to the port.
  `move_to` moves the plunger to the position at the velocity given.
  `set_top_velocity` changes the velocity of the move under way, and of no later one.
  `stop` halts the plunger where it is, and lets a valve that is turning finish.
- **Stands alone:** the C3000MP's own command set.
- **Verified by:** `every_pump_command_has_its_wire_bytes_and_reads_parse` in `crates/lab-drivers/tests/tricontinent_c3000mp.rs`; `initialising_empties_the_syringe_through_the_output`, `the_valve_turns_the_way_it_is_told`, `a_new_top_velocity_changes_the_move_under_way_only`, `a_stop_halts_the_plunger`, `a_stop_lets_a_turning_valve_finish` in `crates/lab-drivers/tests/tricontinent_c3000mp_sim.rs`.

<a id="tricontinent_c3000mp.returns_on_acceptance"></a>
## tricontinent_c3000mp.returns_on_acceptance: a command returns once the pump accepts it, not once it is done

- **Shape:** Operation contract.
- **EARS pattern:** Event-driven.
- **Requirement:** When the pump accepts `initialise`, `turn_clockwise`, `turn_counterclockwise` or `move_to`, then the call returns Ok while the pump carries it out.
  Whether it has ended, and an error on the way, show only in later replies.
- **Relies on:** [`dt.accepted_not_done`](../protocols/dt.md#dt.accepted_not_done).
- **Verified by:** `an_overload_shows_after_the_move_was_accepted_until_the_pump_is_initialised` in `crates/lab-drivers/tests/tricontinent_c3000mp_sim.rs`.

<a id="tricontinent_c3000mp.out_of_range"></a>
## tricontinent_c3000mp.out_of_range: an argument outside the range its command accepts is refused

- **Shape:** Operation contract.
- **EARS pattern:** Unwanted behaviour.
- **Requirement:** If a command's argument is outside the spec's range for it (`DRIVE`, `PORT`, `POSITION` or `TOP_VELOCITY`), then the client refuses it with `OutOfRange`, and nothing is sent.
  The narrower `TOP_VELOCITY_WHILE_BUSY` is the pump's to check, since only the pump knows that it is moving: it refuses a velocity outside it with an error, which fails the call with `Pump`.
- **Stands alone:** the C3000MP's own command set.
- **Verified by:** `a_pump_argument_outside_its_range_is_refused_before_it_is_sent` in `crates/lab-drivers/tests/tricontinent_c3000mp.rs`; `the_pump_refuses_a_velocity_too_high_for_a_move_under_way` in `crates/lab-drivers/tests/tricontinent_c3000mp_sim.rs`.

<a id="tricontinent_c3000mp.pump_error"></a>
## tricontinent_c3000mp.pump_error: an error the pump reports fails the call

- **Shape:** Operation contract.
- **EARS pattern:** Unwanted behaviour.
- **Requirement:** If a reply carries an error code, then the client fails the call with `Pump`, carrying the error.
  `status` and `initialise` differ, as [`tricontinent_c3000mp.status_error`](#tricontinent_c3000mp.status_error) and [`tricontinent_c3000mp.initialise_clears_errors`](#tricontinent_c3000mp.initialise_clears_errors) say.
- **Relies on:** [`dt.busy_from_query`](../protocols/dt.md#dt.busy_from_query).
- **Verified by:** `the_error_in_a_reply_fails_the_call` in `crates/lab-drivers/tests/tricontinent_c3000mp.rs`.

<a id="tricontinent_c3000mp.status_error"></a>
## tricontinent_c3000mp.status_error: the status is returned with its error

- **Shape:** Operation contract.
- **EARS pattern:** Unwanted behaviour.
- **Requirement:** If the reply to `status` carries an error code, then the call succeeds, and the status returned carries the error.
- **Relies on:** [`dt.busy_from_query`](../protocols/dt.md#dt.busy_from_query).
- **Verified by:** `the_status_is_returned_with_its_error` in `crates/lab-drivers/tests/tricontinent_c3000mp.rs`.

<a id="tricontinent_c3000mp.initialise_clears_errors"></a>
## tricontinent_c3000mp.initialise_clears_errors: initialising is not failed by the errors it clears

- **Shape:** Operation contract.
- **EARS pattern:** Unwanted behaviour.
- **Requirement:** If the reply to `initialise` carries a plunger overload, a valve overload or an initialisation failure, then the call succeeds, since the initialisation it starts clears them.
  Any other error fails the call with `Pump`.
- **Relies on:** [`tricontinent_c3000mp.error_until_initialised`](#tricontinent_c3000mp.error_until_initialised), [`tricontinent_c3000mp.newest_error`](#tricontinent_c3000mp.newest_error).
- **Verified by:** `initialising_ignores_only_the_errors_it_clears` in `crates/lab-drivers/tests/tricontinent_c3000mp.rs`; `an_overload_shows_after_the_move_was_accepted_until_the_pump_is_initialised` in `crates/lab-drivers/tests/tricontinent_c3000mp_sim.rs`.

<a id="tricontinent_c3000mp.malformed_reply"></a>
## tricontinent_c3000mp.malformed_reply: a reply that does not say what its command expects fails the call

- **Shape:** Operation contract.
- **EARS pattern:** Unwanted behaviour.
- **Requirement:** If a line arrives that is not a DT reply, or whose data is not a value the command can be answered with, then the client fails the call with `Malformed`.
- **Stands alone:** the transport checks only that a reply is a line, not what it says.
- **Verified by:** `a_reply_with_the_wrong_data_is_malformed` in `crates/lab-drivers/tests/tricontinent_c3000mp.rs`.

<a id="tricontinent_c3000mp.faults"></a>
## tricontinent_c3000mp.faults: the transport's failures reach the caller unchanged

- **Shape:** Operation contract.
- **EARS pattern:** Unwanted behaviour.
- **Requirement:** If the transport fails a request, then the client fails the call with `Transport`, carrying the transport's error unchanged.
- **Refines:** [`line_transport.fails_in_time`](../transports/line.md#line_transport.fails_in_time), [`line_transport.refuses_after_close`](../transports/line.md#line_transport.refuses_after_close), [`line_transport.junk_reply`](../transports/line.md#line_transport.junk_reply).
- **Verified by:** `a_fault_that_closes_the_pumps_connection_fails_every_call_until_a_new_one`, `a_junk_reply_fails_the_pump_call_and_the_connection_carries_on` in `crates/lab-drivers/tests/tricontinent_c3000mp_sim.rs`.

<a id="tricontinent_c3000mp.new_connection"></a>
## tricontinent_c3000mp.new_connection: after a fault, a new client works

- **Shape:** Liveness/Procedural.
- **EARS pattern:** none.
- **Ongoing condition:** a fault failed a call, and the fault has ended.
- **Eventually:** a new client connects and works, even while the owner still holds the old one: the client keeps no state of its own.
- **Refines:** [`line_transport.closes_on_failure`](../transports/line.md#line_transport.closes_on_failure), [`line_transport.reconnect`](../transports/line.md#line_transport.reconnect).
- **Verified by:** `a_fault_that_closes_the_pumps_connection_fails_every_call_until_a_new_one` in `crates/lab-drivers/tests/tricontinent_c3000mp_sim.rs`.

<a id="tricontinent_c3000mp.error_until_initialised"></a>
## tricontinent_c3000mp.error_until_initialised: an overload or a failed initialisation shows until the pump is initialised

- **Kind:** assumption about the device or its protocol.
- **Assumption:** A plunger overload, a valve overload or an initialisation failure stays in the pump's replies until an initialisation clears it.
  The reply to the line that starts that initialisation may still carry it.
- **Relied on by:** [`tricontinent_c3000mp.initialise_clears_errors`](#tricontinent_c3000mp.initialise_clears_errors).
- **Verified by:** review: checked against the product manual, 8694-12 H, chapter 5, "Status and error codes", which says that such errors appear until an initialisation command clears them; it does not say whether the reply to that command still shows them, so the client accepts both.

<a id="tricontinent_c3000mp.newest_error"></a>
## tricontinent_c3000mp.newest_error: a reply shows the newest error

- **Kind:** assumption about the device or its protocol.
- **Assumption:** If the pump refuses a line while it still shows an earlier error, then the reply carries the refusal's error, not the earlier one.
- **Relied on by:** [`tricontinent_c3000mp.initialise_clears_errors`](#tricontinent_c3000mp.initialise_clears_errors).
- **Verified by:** review: checked against the product manual, 8694-12 H, chapter 5, "Status and error codes": the most recent error has precedence in the status byte.

<a id="tricontinent_c3000mp.no_watchdog"></a>
## tricontinent_c3000mp.no_watchdog: the pump does not stop when the host goes silent

- **Kind:** assumption about the device or its protocol.
- **Assumption:** The pump has no comms watchdog: when the host goes silent, it finishes the line it accepted.
  Only a `stop` that reaches it ends a move early, so a lost link leaves the move running.
- **Verified by:** review: checked against the product manual, 8694-12 H, which describes no watchdog and no timeout on the host's silence, and says in chapter 5, "Command execution guidelines", that the pump is busy until the sequence is completed.
