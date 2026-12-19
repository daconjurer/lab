# Line transport

What the line transport (`lab-transport`, module `line`) promises every device that speaks lines over a byte stream.
Verified against the simulator's `echo` device in `crates/lab-transport/tests/transport.rs` and its unit tests, and through each device's client, as the [devices](../devices/) record.
The tests are integration scope and medium size (loopback TCP), deterministic on the run's virtual clock.

<a id="line_transport.lost_link"></a>
## line_transport.lost_link: a lost link fails the request in time and closes the connection

- **Shape:** Operation Contract, rejection path.
- **EARS pattern:** Unwanted behaviour.
- **Category:** Fault Tolerance & Recoverability.
- **Verification tier:** Invariant: a fixed bound on the run's clock, not a service level.
- **Requirement:** If, during a request, the peer drops the connection, never answers, or answers after the timeout, then the request fails with `Disconnected` or `Timeout` no later than the timeout plus the format's `min_gap` on the run's clock, and the transport closes its connection.
  Every later call on that transport fails at once with `Disconnected(NotConnected)`.
  The bound holds up to the runtime's scheduling latency, which the tests allow for explicitly.
- **Verified by:** `a_timeout_closes_the_connection` (unit); `no_reply_times_out_and_closes_the_connection`, `a_slow_reply_times_out`, `drop_disconnects_and_closes_the_connection`, `offline_refuses_connections_until_the_fault_ends`.

<a id="line_transport.junk_reply"></a>
## line_transport.junk_reply: a reply that is not a line fails the request, and the connection carries on

- **Shape:** Operation Contract, rejection path, with a State Invariant split out.
- **EARS pattern:** Unwanted behaviour.
- **Requirement:** If a reply is not a line in the format, then the request fails with `Malformed`, and the connection stays open: the next request is sent, and its result depends only on the peer's reply.
- **Invariant:** a malformed reply never closes the connection.
- **Verified by:** `garbage_is_malformed_and_the_transport_carries_on`, `an_over_long_reply_is_malformed`; the invariant is a candidate for a stateful property test.

<a id="line_transport.reconnect"></a>
## line_transport.reconnect: after a fault, a new connection works

- **Shape:** Liveness/Procedural.
- **EARS pattern:** none.
- **Ongoing condition:** a fault closed a connection ([`line_transport.lost_link`](#line_transport.lost_link)), and the fault has ended.
- **Eventually:** a new connection succeeds, even while the owner still holds the old transport.
  A serial device server serves one client at a time and frees its port once it sees the old connection closed, so connecting may be refused for a moment, and succeeds from then on.
  While the peer refuses connections (the device server is down), connecting fails at once, and it succeeds once the peer accepts again.
- **Verified by:** `drop_disconnects_and_closes_the_connection`, `offline_refuses_connections_until_the_fault_ends`.
