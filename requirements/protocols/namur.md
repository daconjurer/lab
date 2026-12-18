# NAMUR

What NAMUR, the line protocol of IKA's and other lab devices, implies for every device that speaks it.
A device whose dialect differs says so in its own file.

<a id="namur.unconfirmed_write"></a>
## namur.unconfirmed_write: a write is sent, not confirmed

- **Shape:** Operation Contract, stated as a limit.
- **EARS pattern:** Unwanted behaviour.
- **Requirement:** NAMUR writes (setpoints, start and stop) have no reply, so a client returns once a write is sent.
  If the device never gets a write, or ignores it, then the call still succeeds; if the link is lost, then the write's call may succeed and the next request fails.
  A guarantee that a write took effect has to come from reading the device back, where the device can report it.
- **Verified by:** each device's tests, which pin this behaviour down so a change to it is deliberate.

<a id="namur.no_status"></a>
## namur.no_status: on and off cannot be read

- **Shape:** a stated limit.
- **Requirement:** The NAMUR command set has reads for values and setpoints, but none for whether a function such as heating or stirring is on, so a start or a stop cannot be confirmed by reading it back.
- **Verified by:** review, per device.
