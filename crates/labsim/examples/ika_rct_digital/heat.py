"""Heats and stirs the simulated RCT digital in a running labsim, then lets its watchdog trip, in a table.

Uses only the standard library. Start the simulator with the sample config first, which runs virtual time 20 times
faster than real time:

    cargo run -p labsim -- --config crates/labsim/examples/labsim.toml

then run `uv run crates/labsim/examples/ika_rct_digital/heat.py`.
It takes about 25 s of real time for about 8 min of virtual time, read from the control port's `time` command.
It leaves Er02 latched until labsim restarts, so restart labsim before running it again.
"""

import socket
import sys
import time

CONTROL = ("127.0.0.1", 4100)
DEVICE = ("127.0.0.1", 5001)

# Real seconds between two readings: 10 s of virtual time at speed 20.
POLL = 0.5


def read_line(sock: socket.socket) -> str:
    """Reads one line, up to and including LF, without its line end."""
    line = b""
    while not line.endswith(b"\n"):
        byte = sock.recv(1)
        if not byte:
            msg = "connection closed"
            raise ConnectionError(msg)
        line += byte
    return line.decode().strip()


class Rig:
    """The device port and the control port of a running labsim."""

    def __init__(self) -> None:
        """Connects to both ports; real and virtual time are counted from here."""
        self.device = socket.create_connection(DEVICE, timeout=1)
        self.control = socket.create_connection(CONTROL, timeout=1)
        self.real_start = time.monotonic()
        self.virtual_start = self.timestamp()

    def send(self, command: str) -> str | None:
        """Sends a device command, ended by a blank, CR and LF; returns its reply, `None` for a command without one."""
        self.device.sendall(f"{command} \r\n".encode())
        if command.startswith(("IN_", "OUT_WD")):
            return read_line(self.device)
        return None

    def read(self, command: str) -> str:
        """Sends a reading command, which replies `<value> <channel>`, and returns the value."""
        reply = self.send(command)
        if reply is None:
            msg = f"no reply to {command}"
            raise RuntimeError(msg)
        return reply.split()[0]

    def ask(self, command: str) -> list[str]:
        """Sends a control command, which replies `ok <n>`, then n lines; returns those lines."""
        self.control.sendall(f"{command}\n".encode())
        status = read_line(self.control)
        if not status.startswith("ok "):
            msg = f"unexpected reply to {command}: {status}"
            raise RuntimeError(msg)
        return [read_line(self.control) for _ in range(int(status.removeprefix("ok ")))]

    def timestamp(self) -> float:
        """The run's clock as Unix time: `time` replies `timestamp <secs>`, then `speed <n>`."""
        return float(self.ask("time")[0].removeprefix("timestamp "))

    def row(self, note: str = "") -> None:
        """Prints one reading: real and virtual time, plate, medium, speed, and what just happened."""
        virtual = self.timestamp() - self.virtual_start
        real = time.monotonic() - self.real_start
        plate, medium, speed = (self.read(c) for c in ("IN_PV_2", "IN_PV_1", "IN_PV_4"))
        print(f"{real:6.1f}  {virtual:9.1f}  {plate:>8}  {medium:>9}  {speed:>5}  {note}".rstrip())


def main() -> None:
    """Heats to 80 °C and stirs at 600 rpm, arms the watchdog, then goes silent until it trips."""
    rig = Rig()
    if "er02 on" in rig.ask("state rct-1"):
        sys.exit("Er02 is on, left by an earlier run, so the plate will not heat: restart labsim, then run this again.")
    print(f"{'real s':>6}  {'virtual s':>9}  {'plate °C':>8}  {'medium °C':>9}  {'rpm':>5}  event")
    for command in ("OUT_SP_1 80", "OUT_SP_4 600", "START_1", "START_4"):
        rig.send(command)
    rig.row("heating to 80 °C, 600 rpm")
    # About 6 min of virtual time: the plate settles at 80 °C, the medium follows slowly.
    for _ in range(36):
        time.sleep(POLL)
        rig.row()
    echo = rig.send("OUT_WD1@20")
    rig.row(f"watchdog armed, {echo} s; silent")
    # 1.5 s of real time, 30 s of virtual time: past the watchdog's deadline.
    time.sleep(1.5)
    rig.row("watchdog tripped: Er02")
    rig.send("START_1")
    rig.send("START_4")
    rig.row("START_1, START_4 ignored")
    for _ in range(6):
        time.sleep(POLL)
        rig.row()


if __name__ == "__main__":
    main()
