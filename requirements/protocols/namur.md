<!-- Generated from namur.trlc by `just requirements`; do not edit. -->

# NAMUR

What the drivers assume about NAMUR, the line protocol of IKA's and other lab devices.
A device whose dialect differs says so in its own file.

<a id="namur.no_write_reply"></a>
## namur.no_write_reply: a write has no reply

- **Kind:** assumption about the device or its protocol.
- **Assumption:** NAMUR writes (setpoints, start and stop) have no reply.
  A device that never gets a write, or ignores it, says nothing, and a write sent just before the link is lost looks sent.
- **Relied on by:** [`ika_rct_digital.unconfirmed_write`](../devices/ika-rct-digital.md#ika_rct_digital.unconfirmed_write), [`ika_rct_digital.temperature_held`](../devices/ika-rct-digital.md#ika_rct_digital.temperature_held), [`ika_rct_digital.speed_held`](../devices/ika-rct-digital.md#ika_rct_digital.speed_held).
- **Verified by:** review: checked per device against its manual when the device's spec is written.

<a id="namur.no_status"></a>
## namur.no_status: on and off cannot be read

- **Kind:** assumption about the device or its protocol.
- **Assumption:** The NAMUR command set has reads for values and setpoints, but none for whether a function such as heating or stirring is on.
- **Verified by:** review: checked per device against its manual when the device's spec is written.
