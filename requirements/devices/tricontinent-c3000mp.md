<!-- Generated from tricontinent_c3000mp.trlc by `just requirements`; do not edit. -->

# Tricontinent C3000MP

What the Tricontinent C3000MP syringe pump with its 6-way distribution valve does for the lab, through `C3000mpDeviceClient` in `lab-drivers`, module `tricontinent::c3000mp`: one method per DT command.
The commands and their ranges come from the device's spec, `lab_device_specs::tricontinent::c3000mp`, which cites the manual.
The client was never run against a real pump: what the manual leaves open is assumed, as the simulator's module `labsim::tricontinent::c3000mp` lists.

Tests:

- `crates/lab-drivers/tests/tricontinent_c3000mp_sim.rs`: the client against the simulated pump, its commands and every fault kind.
- `crates/lab-drivers/tests/tricontinent_c3000mp.rs`: every command's exact wire bytes against a scripted pump.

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

<a id="tricontinent_c3000mp.faults"></a>
## tricontinent_c3000mp.faults: the transport's failures reach the caller unchanged

- **Shape:** Operation contract.
- **EARS pattern:** Unwanted behaviour.
- **Requirement:** If the transport fails a request, then the client fails the call with `Transport`, carrying the transport's error unchanged.
- **Refines:** [`line_transport.fails_in_time`](../transports/line.md#line_transport.fails_in_time), [`line_transport.junk_reply`](../transports/line.md#line_transport.junk_reply).
- **Verified by:** `every_fault_fails_the_pump_call_and_a_new_connection_works` in `crates/lab-drivers/tests/tricontinent_c3000mp_sim.rs`.
