# Deployment

How each [cell](../architecture.md#inside-a-cell) is meant to get only the drivers its own devices need, as the catalogue of devices grows.

The builds per driver work today; the images and the release around them are planned.

## The cell is the unit

A device is not deployed on its own, and neither is the whole catalogue: what is released is a cell.

| Part of a release | What it is | State |
|---|---|---|
| The gateway | One binary, built with the drivers of that cell's devices | Builds today, without an image |
| `cell.toml` | The cell's devices, their addresses and settings, mounted read-only | Works today |
| The recipe runner | Its own binary and image, the same for every cell | Planned |

The current plan, not yet tried on a real cell, is one Docker Compose release per kind of cell: a container per process, on one small Linux computer in each cell.
Cells with the same devices, at the same addresses and with the same settings, share a release.
A release that changes only the runner then restarts only the runner, and leaves the gateway, which holds the devices, alone.

What belongs to the host stays out of the release: the cell's ID, its secrets, such as the TLS key, the ports, and the volumes for recordings and run history.
Today the ID is still in `cell.toml`; it has to move to the host before two cells can share a release.

The gateway completes its recording when it is told to stop, by SIGTERM as a container's stop sends; one that is killed outright leaves a file without an index and can lose the last minute, by the cell's clock.

## One feature per driver

Each driver sits behind a Cargo feature named `<vendor>-<driver>`, in two places:

- **In `lab-drivers`,** the feature turns on the driver's module and only the dependencies that driver needs.
- **In `lab-gateway`,** a feature of the same name turns on the one in `lab-drivers` and adds the device's `kind` to what `cell.toml` accepts.

The gateway's servers, such as `cell-api`, are features too, and so is `sim`, which runs it on the simulator's clock.
The default features turn everything on, for development; a cell's build turns them off and names its own:

```sh
cargo build --release -p lab-gateway --no-default-features --features cell-api,ika-rct-digital
```

| Driver | Feature | In `lab-drivers` | In `lab-gateway` |
|---|---|---|---|
| IKA RCT digital | `ika-rct-digital` | Yes | Yes |
| Tricontinent C3000MP | `tricontinent-c3000mp` | Yes | Not yet |

The features and the file have to agree, and the gateway checks it: a `kind` that is not built in is refused at startup, before any device is touched.

## Why drivers are chosen when building

- **A cell carries only what it uses.** A fault in one driver, or in a dependency of its own, cannot reach a cell without that device.
- **An update touches only the cells it concerns.** A change to the pump's driver is a new release for the cells with a pump, and for no other.
- **There is nothing to load at run time.** The set of drivers is closed and checked by the compiler, with no plugin interface to keep compatible.

The cost is one gateway build for each distinct set of drivers.
Cells with the same devices share a build, and code that every driver uses, such as the line transport, still concerns every cell.

## Adding a device to the catalogue

1. Add the driver to `lab-drivers` behind its own feature, with only the dependencies it needs and `_shared`, which holds what every driver uses.
2. Add the feature of the same name and the device's `kind` to `lab-gateway`.
3. Add a lint line for the driver on its own to `rust-lint` in the `justfile`, so CI shows that it builds without the others.

No existing cell changes: its features do not name the new driver.

## Planned

- **Features from the file.** The kinds in a cell's `cell.toml` decide its build's features, so the two cannot drift apart.
- **An image per set of drivers,** and the Compose release for each kind of cell.
- **Updates between runs only.** The runner takes no new recipe, and the update waits until the cell is free.
- **A fleet tool,** to deliver releases and roll them back, once there is a second real cell; none is chosen.
