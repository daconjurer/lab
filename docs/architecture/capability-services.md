# Capability services

How a client heats, stirs and reads a device of a [cell](../architecture.md#inside-a-cell), through the cell API.

There is one gRPC service per capability, the same for every device that has it, and every call names its device by the cell's ID for it, as `rct-1`.
The [cell description](cell-description.md) says which devices there are, what each can do and within which limits.

| Service | Commands | Read |
|---|---|---|
| `lab.heating.v1.Heating` | `SetTargetTemperature`, `StopHeating` | `GetHeatingState` |
| `lab.stirring.v1.Stirring` | `SetTargetSpeed`, `StopStirring` | `GetStirringState` |

The protos are in `proto/lab/heating/v1` and `proto/lab/stirring/v1`.
Calls are open to every client that can connect; a [lease](../architecture.md#inside-a-cell) on the commands is planned.

## Versions

A capability's version is in the name of its package, and is the version the device's description gives.
It is also the name of the module its trait lives in, `lab_capabilities::heating::v1`, and a test keeps the three the same.
A change that would break a client is a new version, served beside the old one.

## Commands

A command goes through the device's [actor](device-actor.md), which carries out one request at a time.
It is answered once the device was told, not once the load is hot or the stirrer is at speed.

- **While the device is recovering, a command waits**, for at most its recovery window, usually 5 s.
  A client's deadline should be longer, or it gives up before the gateway answers.
- **Giving up withdraws a command only before it starts.**
  Once started, it is carried out.
- **`DEVICE_UNAVAILABLE` leaves the outcome unknown:** the command may have been refused before it was sent, or lost on its way.
  Setting a target again, or stopping again, is safe.
- **`DEVICE_NEEDS_CONFIRMATION` refuses a new target, and trying again does not help:** after every start of the gateway, and once the device's own watchdog may have switched it off, a person has to check the device and confirm it with `Cell.ConfirmSafe`.
  Stops and reads still work; see [when a person has to confirm the device](device-actor.md#when-a-person-has-to-confirm-the-device).

## Reading the state

A read answers at once with the latest state the actor published, and sends nothing to the device, so it never waits behind a command.
`measured_at` says when the device was read.

| Availability | A read | A command |
|---|---|---|
| Available | The latest reading | Carried out |
| Recovering | The last reading, with its time | Waits |
| Unavailable | `DEVICE_UNAVAILABLE` | `DEVICE_UNAVAILABLE`, at once |

A command does not renew the reading: the next poll does, usually within a second.
So a client that waits for a temperature should wait until the state shows its own target as well, or it may compare against the target before.

The state does not say whether heating or stirring is on, since not every device can report it.

## Errors

Each error has a gRPC status and a `google.rpc.ErrorInfo` detail, whose domain is `lab.cell` and whose reason a client can branch on; the message is for people.

| Reason | Status | Meaning |
|---|---|---|
| `UNKNOWN_DEVICE` | `NOT_FOUND` | The cell has no device with this ID |
| `CAPABILITY_NOT_OFFERED` | `FAILED_PRECONDITION` | The device cannot do this |
| `MISSING_VALUE` | `INVALID_ARGUMENT` | The target was not set, which is not the same as 0 |
| `INVALID_VALUE` | `INVALID_ARGUMENT` | The number is no temperature or speed, as one below absolute zero |
| `OUT_OF_RANGE` | `OUT_OF_RANGE` | The target is outside the device's limits |
| `OFF_STEP` | `INVALID_ARGUMENT` | The target is finer than the device can be set |
| `DEVICE_NEEDS_CONFIRMATION` | `FAILED_PRECONDITION` | The gateway cannot tell whether the device is safe to start, so it is not started until a person confirms it |
| `NO_SUCH_PORT` | `OUT_OF_RANGE` | The device's valve does not have this port |
| `DEVICE_BUSY` | `FAILED_PRECONDITION` | The device is still carrying out a move, and ignored this one |
| `DEVICE_UNAVAILABLE` | `UNAVAILABLE` | The device could not be reached |
| `DEVICE_ERROR` | `INTERNAL` | The device answered something that makes no sense |

Every reason but the last three means that nothing was sent to the device.
No service returns `NO_SUCH_PORT` or `DEVICE_BUSY`: they come from volume control and valve positioning, which drivers implement and the cell API does not serve.
On their own those say what a syringe holds and which port is open, not which vessel the liquid comes from or goes to.
