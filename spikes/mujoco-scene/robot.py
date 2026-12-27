"""URSim: powering it on, the pipetting move, and the stream of what the arm does."""

import socket
import time
from collections.abc import Iterator

from rtde import rtde

from arm import Arm
from scene import RATE, TIP_REACH, VOLUME, WELLS, well_bottom

HOST = "127.0.0.1"
FIELDS = {
    "timestamp": "DOUBLE",
    "actual_q": "VECTOR6D",
    "actual_TCP_pose": "VECTOR6D",
    "actual_digital_output_bits": "UINT64",
    "runtime_state": "UINT32",
}
PLAYING = 2


def power_on(timeout: float = 40) -> None:
    """Powers the arm on and releases its brakes."""
    with socket.create_connection((HOST, 29999), 5) as connection, connection.makefile("rw") as lines:
        lines.readline()

        def ask(command: str) -> str:
            lines.write(command + "\n")
            lines.flush()
            return lines.readline().strip()

        ask("power on")
        end = time.monotonic() + timeout
        while "RUNNING" not in (mode := ask("robotmode")):
            if "IDLE" in mode:
                ask("brake release")
            if time.monotonic() > end:
                raise TimeoutError(mode)
            time.sleep(0.3)


def script(arm: Arm) -> str:
    """The move, in URScript. URSim solves the inverse kinematics, so the scene is checked against its answer."""

    def pose(plate: str, well: str, height: float) -> str:
        x, y, z = well_bottom(arm, plate, well)
        return f"p[{x:.6f}, {y:.6f}, {z + height:.6f}, 3.141593, 0, 0]"

    lines = [f"set_tcp(p[0, 0, {TIP_REACH}, 0, 0, 0])", "set_standard_digital_out(0, False)", f"movej({list(arm.home)}, a=1.4, v=1.0)"]
    for well in WELLS:
        for plate, drawing in zip(arm.plates, (True, False), strict=True):
            lines += [
                f"movej(get_inverse_kin({pose(plate, well, 0.10)}), a=1.4, v=1.0)",
                f"movel({pose(plate, well, 0.001)}, a=0.6, v=0.15)",
                f"set_standard_digital_out(0, {drawing})",
                f"sleep({VOLUME / RATE + 0.4:.2f})",
                f"movel({pose(plate, well, 0.10)}, a=0.6, v=0.15)",
            ]
    lines.append(f"movej({list(arm.home)}, a=1.4, v=1.0)")
    return "def pipetting():\n" + "".join(f"  {line}\n" for line in lines) + "end\n"


def send(program: str) -> None:
    """Runs a URScript program."""
    with socket.create_connection((HOST, 30002), 5) as connection:
        connection.sendall(program.encode())
        time.sleep(0.2)


def go_home(arm: Arm, timeout: float = 30) -> None:
    """Moves the arm home. URSim starts it in a pose of its own, which can hold the pipette below the table."""
    send(f"def go_home():\n  movej({list(arm.home)}, a=1.4, v=1.0)\nend\n")
    end = time.monotonic() + timeout
    for state in stream():
        if all(abs(q - goal) < 0.001 for q, goal in zip(state.actual_q, arm.home, strict=True)) and state.runtime_state != PLAYING:
            return
        if time.monotonic() > end:
            raise TimeoutError("the arm did not get home")


def stream(frequency: float = 125) -> Iterator[rtde.serialize.DataObject]:
    """Yields the arm's state at `frequency`, until the connection ends."""
    connection = rtde.RTDE(HOST, 30004)
    connection.connect()
    try:
        if not connection.send_output_setup(list(FIELDS), list(FIELDS.values()), frequency=frequency):
            raise RuntimeError("URSim refused the fields")
        if not connection.send_start():
            raise RuntimeError("URSim did not start the stream")
        while (state := connection.receive()) is not None:
            yield state
    finally:
        connection.disconnect()
