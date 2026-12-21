<!-- Generated from line.trlc by `just requirements`; do not edit. -->

# Line transport

What the line transport (`lab-transport`, module `line`) promises every device that speaks lines over a byte stream.
Verified against the simulator's `echo` device, and through each device's client, as the devices' requirements record.
The tests are integration scope and medium size (loopback TCP), deterministic on the run's virtual clock.

<a id="line_transport.fails_in_time"></a>
## line_transport.fails_in_time: a lost link fails the request within the timeout

- **Shape:** Operation contract.
- **EARS pattern:** Unwanted behaviour.
- **Category:** Fault tolerance.
- **Verification tier:** Invariant.
- **Requirement:** If, during a request, the peer drops the connection, never answers, or answers after the timeout, then the request fails with `Disconnected` or `Timeout` no later than the timeout plus the format's `min_gap` on the run's clock.
  A request that times out waits the whole timeout first.
  The bound holds up to the runtime's scheduling latency, which the tests allow for explicitly.
- **Verified by:** `a_lost_link_fails_the_request_within_the_timeout`, `a_slow_reply_times_out`, `drop_disconnects_and_closes_the_connection`, `offline_refuses_connections_until_the_fault_ends` in `crates/lab-transport/tests/transport.rs`.

<a id="line_transport.closes_on_failure"></a>
## line_transport.closes_on_failure: a request that fails on a lost link closes the connection

- **Shape:** Operation contract.
- **EARS pattern:** Unwanted behaviour.
- **Requirement:** If a request fails with `Disconnected` or `Timeout`, then the transport closes its connection, so the peer sees it closed while the owner still holds the transport.
- **Verified by:** `a_timeout_closes_the_socket` in `crates/lab-transport/tests/transport.rs`.

<a id="line_transport.refuses_after_close"></a>
## line_transport.refuses_after_close: a closed transport refuses every later call

- **Shape:** Operation contract.
- **EARS pattern:** State-driven.
- **Requirement:** While the transport's connection is closed, every call fails at once with `Disconnected(NotConnected)`, and nothing is sent.
- **Verified by:** `no_reply_times_out_and_closes_the_connection`, `drop_disconnects_and_closes_the_connection` in `crates/lab-transport/tests/transport.rs`.

<a id="line_transport.junk_reply"></a>
## line_transport.junk_reply: a reply that is not a line fails the request, and the connection carries on

- **Shape:** Operation contract.
- **EARS pattern:** Unwanted behaviour.
- **Requirement:** If a reply is not a line in the format, then the request fails with `Malformed`, and the connection stays open: the next request is sent, and its result depends only on the peer's reply.
- **Verified by:** `garbage_is_malformed_and_the_transport_carries_on`, `an_over_long_reply_is_malformed` in `crates/lab-transport/tests/transport.rs`.

<a id="line_transport.reconnect"></a>
## line_transport.reconnect: after a fault, a new connection works

- **Shape:** Liveness/Procedural.
- **EARS pattern:** none.
- **Ongoing condition:** a fault closed a connection ([`line_transport.closes_on_failure`](#line_transport.closes_on_failure)), and the fault has ended.
- **Eventually:** a new connection succeeds, even while the owner still holds the old transport.
  A serial device server serves one client at a time and frees its port once it sees the old connection closed, so connecting may be refused for a moment, and succeeds from then on.
  While the peer refuses connections (the device server is down), connecting fails at once, and it succeeds once the peer accepts again.
- **Verified by:** `drop_disconnects_and_closes_the_connection`, `offline_refuses_connections_until_the_fault_ends` in `crates/lab-transport/tests/transport.rs`.
