<!-- Generated from dt.trlc by `just requirements`; do not edit. -->

# DT

What the drivers assume about DT (Data Terminal), the line protocol of Tricontinent's syringe pumps.
A device whose dialect differs says so in its own file.

<a id="dt.busy_from_query"></a>
## dt.busy_from_query: only the status query says whether a device is busy

- **Kind:** assumption about the device or its protocol.
- **Assumption:** Every reply has a status byte with a busy bit and an error code.
  The error code is valid in every reply, and the busy bit only in the reply to `Q`.
- **Relied on by:** [`tricontinent_c3000mp.pump_error`](../devices/tricontinent-c3000mp.md#tricontinent_c3000mp.pump_error), [`tricontinent_c3000mp.status_error`](../devices/tricontinent-c3000mp.md#tricontinent_c3000mp.status_error), [`tricontinent_c3000mp.volume_measured`](../devices/tricontinent-c3000mp.md#tricontinent_c3000mp.volume_measured).
- **Verified by:** review: checked per device against its manual when the device's spec is written.

<a id="dt.accepted_not_done"></a>
## dt.accepted_not_done: a reply says that a command was accepted, not that it is done

- **Kind:** assumption about the device or its protocol.
- **Assumption:** A device answers a line at once and carries it out afterwards, so an error during a move, such as an overload, is only in the replies that come after it.
- **Relied on by:** [`tricontinent_c3000mp.returns_on_acceptance`](../devices/tricontinent-c3000mp.md#tricontinent_c3000mp.returns_on_acceptance), [`tricontinent_c3000mp.overload_reported`](../devices/tricontinent-c3000mp.md#tricontinent_c3000mp.overload_reported), [`tricontinent_c3000mp.busy`](../devices/tricontinent-c3000mp.md#tricontinent_c3000mp.busy).
- **Verified by:** review: checked per device against its manual when the device's spec is written.
