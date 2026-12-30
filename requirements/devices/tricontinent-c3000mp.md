<!-- Generated from tricontinent_c3000mp.trlc by `just requirements`; do not edit. -->

# Tricontinent C3000MP

What the Tricontinent C3000MP syringe pump with its 6-way distribution valve does for the lab, through two types in `lab-drivers`, module `tricontinent::c3000mp`: `C3000mpDeviceClient`, one method per DT command, and `C3000mpDriver`, the lab capabilities on it.
The commands and their ranges come from the device's spec, `lab_device_specs::tricontinent::c3000mp`, which cites the manual.
Neither was ever run against a real pump: what they take from the manual about the pump's behaviour is recorded below and in `dt` as assumptions, which a test against the simulator cannot confirm.

Tests:

- `crates/lab-drivers/tests/tricontinent_c3000mp_sim.rs`: the client and the driver against the simulated pump, what each command and capability does and every fault kind.
- `crates/lab-drivers/tests/tricontinent_c3000mp.rs`: every command's exact wire bytes, the errors and the malformed replies, against a scripted device.
- `crates/lab-drivers/tests/tricontinent_c3000mp_conformance.rs`: the capability traits' contracts, which are not restated here.

<a id="tricontinent_c3000mp.reads"></a>
## tricontinent_c3000mp.reads: reads return what the pump holds

- **Shape:** Operation contract.
- **EARS pattern:** Event-driven.
- **Requirement:** Given the pump in a known state, when each read is sent (`status`, `position`, `port`, `initialised`, `firmware`, `configuration`), then the client returns the value the pump holds, in the pump's units.
- **Stands alone:** the C3000MP's own command set.
- **Verified by:** `every_pump_command_has_its_wire_bytes_and_reads_parse` in `crates/lab-drivers/tests/tricontinent_c3000mp.rs`; `reads_return_what_the_pump_holds`, `a_slow_reply_within_the_timeout_is_read_from_the_pump` in `crates/lab-drivers/tests/tricontinent_c3000mp_sim.rs`.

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

<a id="tricontinent_c3000mp.connecting_moves_nothing"></a>
## tricontinent_c3000mp.connecting_moves_nothing: connecting moves nothing

- **Shape:** Operation contract.
- **EARS pattern:** Event-driven.
- **Category:** Safety.
- **Verification tier:** Invariant.
- **Requirement:** When a driver is made on a new connection, then it only reads from the pump.
  A pump that is not initialised stays so, and a move on it fails with `CapabilityError::Device`: initialising pushes the syringe's liquid out, so it is only done when asked for.
- **Stands alone:** the C3000MP must be initialised before it moves, which moves liquid.
- **Verified by:** `connecting_only_reads` in `crates/lab-drivers/tests/tricontinent_c3000mp_sim.rs`.

<a id="tricontinent_c3000mp.setup_checked"></a>
## tricontinent_c3000mp.setup_checked: a setup the pump does not have is refused

- **Shape:** Operation contract.
- **EARS pattern:** Unwanted behaviour.
- **Requirement:** If the configuration names a port the valve does not have, then no driver is made: it fails with `CapabilityError::NoSuchPort`, and nothing is sent.
  If the pump reports a valve other than the 6-way distribution valve, then no driver is made: it fails with `CapabilityError::Device`.
- **Relies on:** [`tricontinent_c3000mp.configured_as_fitted`](#tricontinent_c3000mp.configured_as_fitted).
- **Verified by:** `a_setup_the_pump_does_not_have_is_refused` in `crates/lab-drivers/tests/tricontinent_c3000mp.rs`.

<a id="tricontinent_c3000mp.initialising"></a>
## tricontinent_c3000mp.initialising: initialising empties the syringe through the waste port

- **Shape:** Operation contract.
- **EARS pattern:** Event-driven.
- **Requirement:** When the pump is initialised through the capabilities, then it pushes what the syringe holds out through the configured waste port, with the force the manual recommends for the syringe's size, and then accepts moves.
  It does so after an overload too, which only initialising clears.
- **Relies on:** [`tricontinent_c3000mp.configured_as_fitted`](#tricontinent_c3000mp.configured_as_fitted).
- **Verified by:** `initialising_conforms` in `crates/lab-drivers/tests/tricontinent_c3000mp_conformance.rs`; `initialising_empties_the_syringe_into_the_waste`, `a_small_syringe_is_initialised_with_less_force`, `an_overload_during_a_move_is_reported_until_initialised` in `crates/lab-drivers/tests/tricontinent_c3000mp_sim.rs`.

<a id="tricontinent_c3000mp.flow_rate"></a>
## tricontinent_c3000mp.flow_rate: a move runs at the flow rate asked for

- **Shape:** Operation contract.
- **EARS pattern:** Event-driven.
- **Requirement:** When a move is asked for, then the pump makes it at the velocity nearest the flow rate, sent on the same line as the move.
  The highest flow rate is the syringe's at the pump's top velocity, or the 1500 µL/s the manual recommends through the 6-way valve, whichever is lower.
- **Relies on:** [`tricontinent_c3000mp.configured_as_fitted`](#tricontinent_c3000mp.configured_as_fitted).
- **Verified by:** `limits_come_from_the_syringe_and_the_valve` in `crates/lab-drivers/tests/tricontinent_c3000mp.rs`; `a_dispense_takes_the_time_its_flow_rate_says` in `crates/lab-drivers/tests/tricontinent_c3000mp_sim.rs`.

<a id="tricontinent_c3000mp.volume_measured"></a>
## tricontinent_c3000mp.volume_measured: the volume reported is the one held

- **Shape:** State invariant.
- **EARS pattern:** State-driven.
- **Requirement:** While the pump is initialised and shows no error, the driver reports the volume from the plunger's position, as read from the pump, so it is right during a move and after a move stopped part way.
- **Relies on:** [`tricontinent_c3000mp.configured_as_fitted`](#tricontinent_c3000mp.configured_as_fitted), [`dt.busy_from_query`](../protocols/dt.md#dt.busy_from_query).
- **Verified by:** `a_move_stopped_part_way_reports_the_volume_really_held` in `crates/lab-drivers/tests/tricontinent_c3000mp_sim.rs`.

<a id="tricontinent_c3000mp.volume_unknown"></a>
## tricontinent_c3000mp.volume_unknown: a pump that is not initialised reports no volume

- **Shape:** Operation contract.
- **EARS pattern:** Unwanted behaviour.
- **Requirement:** If the pump is not initialised, as after a power cut, then reading the volume fails with `CapabilityError::Device`, rather than report one the syringe may not hold.
  That includes while it initialises, and after an initialisation was stopped: the initialising state says when it is done.
- **Stands alone:** the C3000MP counts the plunger's position from where initialising leaves it.
- **Verified by:** `a_pump_that_is_not_initialised_reports_no_volume` in `crates/lab-drivers/tests/tricontinent_c3000mp_sim.rs`.

<a id="tricontinent_c3000mp.overload_reported"></a>
## tricontinent_c3000mp.overload_reported: an overload during a move is reported

- **Shape:** Operation contract.
- **EARS pattern:** Unwanted behaviour.
- **Requirement:** If the plunger or the valve overloads during a move, then reading the volume or the port fails with `CapabilityError::Device`, and the pump reads as not initialised, until it is initialised again.
- **Relies on:** [`dt.accepted_not_done`](../protocols/dt.md#dt.accepted_not_done).
- **Verified by:** `an_overload_during_a_move_is_reported_until_initialised` in `crates/lab-drivers/tests/tricontinent_c3000mp_sim.rs`.

<a id="tricontinent_c3000mp.stop_after_overload"></a>
## tricontinent_c3000mp.stop_after_overload: a stop succeeds when an overload has already ended the move

- **Shape:** Operation contract.
- **EARS pattern:** Unwanted behaviour.
- **Requirement:** If the reply to a stop carries a plunger overload, a valve overload or an initialisation failure, then `stop_move` succeeds, since no move is left to stop.
  Reading the volume still fails with that error, and any other error fails the stop with `CapabilityError::Device`.
- **Relies on:** [`tricontinent_c3000mp.error_until_initialised`](#tricontinent_c3000mp.error_until_initialised).
- **Verified by:** `a_stop_fails_only_on_an_error_that_did_not_end_the_move` in `crates/lab-drivers/tests/tricontinent_c3000mp.rs`; `an_overload_during_a_move_is_reported_until_initialised` in `crates/lab-drivers/tests/tricontinent_c3000mp_sim.rs`.

<a id="tricontinent_c3000mp.busy"></a>
## tricontinent_c3000mp.busy: a busy pump refuses another move

- **Shape:** Operation contract.
- **EARS pattern:** State-driven.
- **Requirement:** While the pump carries out a move, a valve turn or an initialisation, asking for another fails with `CapabilityError::Busy`, and the one under way goes on.
- **Relies on:** [`dt.accepted_not_done`](../protocols/dt.md#dt.accepted_not_done).
- **Verified by:** `a_busy_pump_refuses_every_other_move` in `crates/lab-drivers/tests/tricontinent_c3000mp_sim.rs`.

<a id="tricontinent_c3000mp.move_not_resent"></a>
## tricontinent_c3000mp.move_not_resent: a move is never sent twice

- **Shape:** Operation contract.
- **EARS pattern:** Unwanted behaviour.
- **Category:** Safety.
- **Verification tier:** Invariant.
- **Requirement:** If the reply to a move is lost, then the call fails with `CapabilityError::Unavailable`, and the driver does not send the move again.
  A move names the volume to end at, so a caller that asks for it again moves no more liquid than was asked for.
- **Refines:** [`line_transport.fails_in_time`](../transports/line.md#line_transport.fails_in_time).
- **Verified by:** `a_move_whose_reply_is_lost_is_not_sent_again` in `crates/lab-drivers/tests/tricontinent_c3000mp_sim.rs`.

<a id="tricontinent_c3000mp.faults"></a>
## tricontinent_c3000mp.faults: the transport's failures reach the caller unchanged

- **Shape:** Operation contract.
- **EARS pattern:** Unwanted behaviour.
- **Requirement:** If the transport fails a request, then the client fails the call with `Transport`, carrying the transport's error unchanged.
- **Refines:** [`line_transport.fails_in_time`](../transports/line.md#line_transport.fails_in_time), [`line_transport.refuses_after_close`](../transports/line.md#line_transport.refuses_after_close), [`line_transport.junk_reply`](../transports/line.md#line_transport.junk_reply).
- **Verified by:** `a_fault_that_closes_the_pumps_connection_fails_every_call_until_a_new_one`, `a_junk_reply_fails_the_pump_call_and_the_connection_carries_on` in `crates/lab-drivers/tests/tricontinent_c3000mp_sim.rs`.

<a id="tricontinent_c3000mp.calls_end"></a>
## tricontinent_c3000mp.calls_end: every call ends within the timeout when the pump goes silent

- **Shape:** Operation contract.
- **EARS pattern:** Unwanted behaviour.
- **Requirement:** If the pump stops answering, then every call through the capabilities ends within the transport's timeout, after the format's `min_gap`, with `CapabilityError::Unavailable`: its first request without a reply fails and closes the connection.
  That includes a stop, which the pump answers.
  It is the bound the gateway's `Driver` contract asks of a driver.
- **Refines:** [`line_transport.fails_in_time`](../transports/line.md#line_transport.fails_in_time), [`line_transport.closes_on_failure`](../transports/line.md#line_transport.closes_on_failure), [`line_transport.refuses_after_close`](../transports/line.md#line_transport.refuses_after_close).
- **Verified by:** `every_call_on_a_silent_pump_ends_within_the_timeout` in `crates/lab-drivers/tests/tricontinent_c3000mp_sim.rs`.

<a id="tricontinent_c3000mp.new_connection"></a>
## tricontinent_c3000mp.new_connection: after a fault, a new client works

- **Shape:** Liveness/Procedural.
- **EARS pattern:** none.
- **Ongoing condition:** a fault failed a call, and the fault has ended.
- **Eventually:** a new client connects and works, even while the owner still holds the old one, and finds the pump's move still under way or done: the client keeps no state of its own.
- **Refines:** [`line_transport.closes_on_failure`](../transports/line.md#line_transport.closes_on_failure), [`line_transport.reconnect`](../transports/line.md#line_transport.reconnect).
- **Verified by:** `a_move_whose_reply_is_lost_is_not_sent_again`, `a_fault_that_closes_the_pumps_connection_fails_every_call_until_a_new_one` in `crates/lab-drivers/tests/tricontinent_c3000mp_sim.rs`.

<a id="tricontinent_c3000mp.error_until_initialised"></a>
## tricontinent_c3000mp.error_until_initialised: an overload or a failed initialisation shows until the pump is initialised

- **Kind:** assumption about the device or its protocol.
- **Assumption:** A plunger overload, a valve overload or an initialisation failure stays in the pump's replies until an initialisation clears it.
  The reply to the line that starts that initialisation may still carry it.
- **Relied on by:** [`tricontinent_c3000mp.initialise_clears_errors`](#tricontinent_c3000mp.initialise_clears_errors), [`tricontinent_c3000mp.stop_after_overload`](#tricontinent_c3000mp.stop_after_overload).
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

<a id="tricontinent_c3000mp.configured_as_fitted"></a>
## tricontinent_c3000mp.configured_as_fitted: the configuration says what is fitted

- **Kind:** assumption of use, on whoever calls the driver.
- **Assumption:** The syringe's size and the input and waste ports in the configuration are the ones fitted: the pump cannot report them.
  A wrong size makes every volume and flow rate wrong, and a wrong waste port sends the syringe's liquid elsewhere.
- **Relied on by:** [`tricontinent_c3000mp.setup_checked`](#tricontinent_c3000mp.setup_checked), [`tricontinent_c3000mp.initialising`](#tricontinent_c3000mp.initialising), [`tricontinent_c3000mp.flow_rate`](#tricontinent_c3000mp.flow_rate), [`tricontinent_c3000mp.volume_measured`](#tricontinent_c3000mp.volume_measured).
- **Verified by:** review: checked by whoever writes the cell's configuration.

<a id="tricontinent_c3000mp.unattended_move"></a>
## tricontinent_c3000mp.unattended_move: a caller that must stop a move stops it

- **Kind:** assumption of use, on whoever calls the driver.
- **Assumption:** The pump does not stop when the host goes silent ([`tricontinent_c3000mp.no_watchdog`](#tricontinent_c3000mp.no_watchdog)), so a move under way finishes, and moves no more than the volume it was asked for.
- **Verified by:** review: checked where the gateway applies a run's safe state.
