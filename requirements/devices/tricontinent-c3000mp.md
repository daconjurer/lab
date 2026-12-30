<!-- Generated from tricontinent_c3000mp.trlc by `just requirements`; do not edit. -->

# Tricontinent C3000MP

What the Tricontinent C3000MP syringe pump with its 6-way distribution valve does for the lab, through two types in `lab-drivers`, module `tricontinent::c3000mp`: `C3000mpDeviceClient`, one method per DT command, and `C3000mpDriver`, the lab capabilities on it.
The commands and their ranges come from the device's spec, `lab_device_specs::tricontinent::c3000mp`, which cites the manual.
The driver was never run against a real pump: what the manual leaves open is assumed, as the simulator's module `labsim::tricontinent::c3000mp` lists.

Tests:

- `crates/lab-drivers/tests/tricontinent_c3000mp_sim.rs`: the client and the driver against the simulated pump, the moves and every fault kind.
- `crates/lab-drivers/tests/tricontinent_c3000mp.rs`: every command's exact wire bytes against a scripted pump.
- `crates/lab-drivers/tests/tricontinent_c3000mp_conformance.rs`: the capability traits' contracts, which are not restated here.

<a id="tricontinent_c3000mp.reads"></a>
## tricontinent_c3000mp.reads: reads return what the pump holds

- **Shape:** Operation contract.
- **EARS pattern:** Event-driven.
- **Requirement:** Given the pump in a known state, when each read is sent (`status`, `position`, `port`, `initialized`, `firmware`, `configuration`), then the client returns the value the pump holds, in the pump's units.
- **Stands alone:** the C3000MP's own command set.
- **Verified by:** `every_pump_command_has_its_wire_bytes_and_reads_parse` in `crates/lab-drivers/tests/tricontinent_c3000mp.rs`; `reads_return_what_the_pump_holds` in `crates/lab-drivers/tests/tricontinent_c3000mp_sim.rs`.

<a id="tricontinent_c3000mp.writes"></a>
## tricontinent_c3000mp.writes: commands reach the pump

- **Shape:** Operation contract.
- **EARS pattern:** Event-driven.
- **Requirement:** When each command is sent (`initialize`, `turn_clockwise`, `turn_counterclockwise`, `set_top_velocity`, `move_to`, `stop`), then the pump carries it out as the spec says.
- **Stands alone:** the C3000MP's own command set.
- **Verified by:** `every_pump_command_has_its_wire_bytes_and_reads_parse` in `crates/lab-drivers/tests/tricontinent_c3000mp.rs`; `reads_return_what_the_pump_holds` in `crates/lab-drivers/tests/tricontinent_c3000mp_sim.rs`.

<a id="tricontinent_c3000mp.out_of_range"></a>
## tricontinent_c3000mp.out_of_range: an argument outside the spec's range is refused

- **Shape:** Operation contract.
- **EARS pattern:** Unwanted behaviour.
- **Requirement:** If a command's argument is outside the spec's range, then the client refuses it with `OutOfRange`, and nothing is sent.
- **Stands alone:** the C3000MP's own command set.
- **Verified by:** `a_pump_argument_outside_its_range_is_refused_before_it_is_sent` in `crates/lab-drivers/tests/tricontinent_c3000mp.rs`.

<a id="tricontinent_c3000mp.pump_error"></a>
## tricontinent_c3000mp.pump_error: an error the pump reports fails the call

- **Shape:** Operation contract.
- **EARS pattern:** Unwanted behaviour.
- **Requirement:** If a reply carries an error code, then the client fails the call with `Pump`, carrying the error.
  There are two exceptions: `status` returns the error, and `initialize` ignores an overload or a failed initialisation, since those stay in the replies until the initialisation it starts clears them.
- **Relies on:** [`dt.busy_from_query`](../protocols/dt.md#dt.busy_from_query).
- **Verified by:** `the_error_in_a_reply_fails_the_call` in `crates/lab-drivers/tests/tricontinent_c3000mp.rs`.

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
- **EARS pattern:** Ubiquitous.
- **Requirement:** The driver reports the volume from the plunger's position, as read from the pump, so it is right during a move and after a move stopped part way.
- **Relies on:** [`tricontinent_c3000mp.configured_as_fitted`](#tricontinent_c3000mp.configured_as_fitted), [`dt.busy_from_query`](../protocols/dt.md#dt.busy_from_query).
- **Verified by:** `a_move_stopped_part_way_reports_the_volume_really_held` in `crates/lab-drivers/tests/tricontinent_c3000mp_sim.rs`.

<a id="tricontinent_c3000mp.overload_reported"></a>
## tricontinent_c3000mp.overload_reported: an overload during a move is reported

- **Shape:** Operation contract.
- **EARS pattern:** Unwanted behaviour.
- **Requirement:** If the plunger or the valve overloads during a move, then reading the volume or the port fails with `CapabilityError::Device`, and the pump reads as not initialised, until it is initialised again.
- **Relies on:** [`dt.accepted_not_done`](../protocols/dt.md#dt.accepted_not_done).
- **Verified by:** `an_overload_during_a_move_is_reported_until_initialised` in `crates/lab-drivers/tests/tricontinent_c3000mp_sim.rs`.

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
- **Refines:** [`line_transport.fails_in_time`](../transports/line.md#line_transport.fails_in_time), [`line_transport.junk_reply`](../transports/line.md#line_transport.junk_reply).
- **Verified by:** `every_fault_fails_the_pump_call_and_a_new_connection_works` in `crates/lab-drivers/tests/tricontinent_c3000mp_sim.rs`.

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
- **Verified by:** `a_move_whose_reply_is_lost_is_not_sent_again`, `every_fault_fails_the_pump_call_and_a_new_connection_works` in `crates/lab-drivers/tests/tricontinent_c3000mp_sim.rs`.

<a id="tricontinent_c3000mp.configured_as_fitted"></a>
## tricontinent_c3000mp.configured_as_fitted: the configuration says what is fitted

- **Kind:** assumption of use, on whoever calls the driver.
- **Assumption:** The syringe's size and the input and waste ports in the configuration are the ones fitted: the pump cannot report them.
  A wrong size makes every volume and flow rate wrong, and a wrong waste port sends the syringe's liquid elsewhere.
- **Relied on by:** [`tricontinent_c3000mp.setup_checked`](#tricontinent_c3000mp.setup_checked), [`tricontinent_c3000mp.initialising`](#tricontinent_c3000mp.initialising), [`tricontinent_c3000mp.flow_rate`](#tricontinent_c3000mp.flow_rate), [`tricontinent_c3000mp.volume_measured`](#tricontinent_c3000mp.volume_measured).
- **Verified by:** review: checked by whoever writes the cell's configuration.

<a id="tricontinent_c3000mp.no_watchdog"></a>
## tricontinent_c3000mp.no_watchdog: a caller that must stop a move stops it

- **Kind:** assumption of use, on whoever calls the driver.
- **Assumption:** The pump has no comms watchdog: if the host goes silent, a move under way finishes, and moves no more than the volume it was asked for.
- **Verified by:** review: checked where the gateway applies a run's safe state.
