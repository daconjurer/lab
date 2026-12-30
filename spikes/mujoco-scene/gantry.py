"""The gantry, run by grblHAL's own firmware in a simulator: `watch` fills the vessels over and over in a window, `run`
fills them once, checks the result and draws it as out/gantry.mp4.

The controller takes one client, so the program that drives it is also the one that draws it. On macOS `watch` needs
`mjpython`.
"""

import json
import re
import socket
import sys
import threading
import time
from collections.abc import Iterator

import numpy as np

from film import FPS, film
from gantry_scene import MOUNT, NEEDLE, PER_MM, PULLOFF, REACH, STOCK, SYRINGE, VESSELS, GantryScene
from scene import HERE

DOSES = {"beaker": 25_000.0, "vial": 8_000.0, "flask": 18_000.0}  # µL
CLEAR = 0.010  # above the tallest vessel when moving across the deck, and below a rim when dispensing
PUSH = 1200  # mm of piston a minute, which is 3.3 mL/s
SETTLE = "G4 P0.1"  # a pause at each end of a stroke
TOLERANCE = 0.02  # mm; a motor step is 0.0125
SETTINGS = {
    10: 4099,  # report the position the controller believes in, also while homing
    100: 80, 101: 80, 102: 400, 103: 400,  # motor steps per mm: X, Y, Z and the pump
    110: 12000, 111: 12000, 112: 3000, 113: 1800,  # mm per minute at most
    120: 1000, 121: 1000, 122: 400, 123: 400,  # mm per second squared
    130: REACH[0] * 1000 + 2, 131: REACH[1] * 1000 + 2, 132: REACH[2] * 1000 + 2, 133: 62,  # travel in mm
    44: 4, 45: 3, 46: 8,  # homing: Z first, then X and Y, then the pump
    24: 300, 25: 3000, 27: PULLOFF * 1000, 22: 1,
    20: 1,  # refuse a move beyond the travel
}


class Grbl:
    """One connection to the controller. `rows` gets every report: the time, the state, where the controller believes the
    machine is, and where the simulated machine is, both in mm from the limit switches."""

    def __init__(self) -> None:
        self.rows: list[tuple[float, str, list[float], list[float]]] = []
        self.failure = ""
        self.replies = threading.Semaphore(0)
        self.socket = socket.create_connection(("127.0.0.1", 2323), 5)
        self.socket.settimeout(None)
        threading.Thread(target=self._read, daemon=True).start()
        time.sleep(1.2)  # the simulator reads nothing in its first second
        self.socket.sendall(b"\x18")
        time.sleep(0.5)
        self.failure, self.replies = "", threading.Semaphore(0)
        threading.Thread(target=self._poll, daemon=True).start()

    def _poll(self) -> None:
        while True:
            try:
                self.socket.sendall(b"?")
            except OSError:
                return
            time.sleep(0.02)

    def _read(self) -> None:
        with self.socket.makefile() as lines:
            for line in map(str.strip, lines):
                if report := re.match(r"<(\w+).*\|MPos:([-\d.,]+).*\|SIM:([-\d.,]+)", line):
                    believed, machine = ([float(n) for n in report[i].split(",")] for i in (2, 3))
                    self.rows.append((time.monotonic(), report[1], believed, machine))
                elif line == "ok":
                    self.replies.release()
                elif line.startswith(("error", "ALARM")):
                    self.failure = line
                    self.replies.release()
        self.failure = "the controller closed the connection"
        self.replies.release()

    def send(self, line: str) -> None:
        """Sends a line and waits for its reply, which for a move comes when it is queued."""
        self.socket.sendall(line.encode() + b"\n")
        if not self.replies.acquire(timeout=60):
            raise TimeoutError(line)
        if self.failure:
            raise RuntimeError(f"{line}: {self.failure}")

    def finish(self) -> None:
        """Waits until the queued moves are done, which a dwell does."""
        self.send("G4 P0.05")


def prepare(grbl: Grbl) -> None:
    """Homes the machine, and moves the origin of the program's coordinates to the deck and the tool's end."""
    grbl.send("$X")
    for setting, value in SETTINGS.items():
        grbl.send(f"${setting}={value:g}")
    grbl.send("$H")
    x, y, z = -1000 * (MOUNT - (0, 0, NEEDLE.length))
    grbl.send(f"G10 L2 P1 X{x:.3f} Y{y:.3f} Z{z:.3f} A{-PULLOFF * 1000:.3f}")
    grbl.send("G21 G90 G54")


def fill(grbl: Grbl) -> None:
    """Puts each dose in its vessel, a syringe at a time, with the needle just inside the rim."""
    safe = 1000 * (max(shape.base + shape.top for shape in VESSELS.values()) + CLEAR)
    for name, dose in DOSES.items():
        shape = VESSELS[name]
        x, y = 1000 * shape.at
        grbl.send(f"G0 Z{safe:.3f}")
        grbl.send(f"G0 X{x:.3f} Y{y:.3f}")
        grbl.send(f"G0 Z{1000 * (shape.base + shape.top - CLEAR):.3f}")
        while dose > 0:
            stroke = min(dose, SYRINGE)
            grbl.send(f"G1 A{-stroke / PER_MM:.4f} F{PUSH}")
            grbl.send(SETTLE)
            grbl.send("G1 A0")
            grbl.send(SETTLE)
            dose -= stroke
    grbl.send(f"G0 Z{1000 * REACH[2]:.3f}")
    grbl.send("G0 X0 Y0")
    grbl.finish()


def watch() -> None:
    import mujoco.viewer

    grbl, scene, starts = Grbl(), GantryScene(), []

    def work() -> None:
        prepare(grbl)
        while True:
            fill(grbl)
            time.sleep(3)
            starts.append(len(grbl.rows))

    worker = threading.Thread(target=work, daemon=True)
    worker.start()
    done = 0
    with mujoco.viewer.launch_passive(scene.model, scene.data, show_left_ui=False, show_right_ui=False) as viewer:
        viewer.cam.lookat[:] = (0.36, 0.13, 0.16)
        viewer.cam.distance, viewer.cam.azimuth, viewer.cam.elevation = 1.25, 80, -20
        while viewer.is_running() and worker.is_alive():
            with viewer.lock():
                while done < len(grbl.rows):
                    if starts and done >= starts[0]:
                        starts.pop(0)
                        scene.reset()
                    scene.update(np.array(grbl.rows[done][3]))
                    done += 1
            viewer.sync()
            time.sleep(1 / 60)


def run() -> None:
    grbl = Grbl()
    prepare(grbl)
    homed = len(grbl.rows)
    begun = time.monotonic()
    fill(grbl)
    rows = list(grbl.rows)
    print(f"homed, then filled {len(DOSES)} vessels in {time.monotonic() - begun:.1f} s, {len(rows)} positions")
    (HERE / "out").mkdir(exist_ok=True)
    (HERE / "out/gantry.jsonl").write_text("".join(json.dumps(row) + "\n" for row in rows))
    failures = check(rows, homed)
    scene = GantryScene()

    def frames() -> Iterator[None]:
        sample = 0
        for at in np.arange(rows[0][0], rows[-1][0], 1 / FPS):
            while sample < len(rows) and rows[sample][0] <= at:
                scene.update(np.array(rows[sample][3]))
                sample += 1
            yield

    film(HERE / "out/gantry.mp4", scene.model, scene.data, frames())
    if failures:
        sys.exit("FAILED: " + "; ".join(failures))
    print("all checks passed")


def check(rows: list, homed: int) -> list[str]:
    """Follows the run in the scene, and returns what is wrong with it."""
    failures, scene, touched, off = [], GantryScene(), set(), 0.0
    for _, _, _, machine in rows:
        before = dict(scene.volumes)
        scene.update(np.array(machine))
        touched |= scene.touching()
        for name, shape in VESSELS.items():
            if scene.volumes[name] > before[name]:
                off = max(off, 1000 * float(np.hypot(*(scene.end[:2] - shape.at))))
    # Only while it stands still: the two are read about 1 ms apart, which is 0.2 mm at full speed.
    still = [now for last, now in zip(rows[homed:], rows[homed + 1 :], strict=False) if now[3] == last[3]]
    apart = max(float(np.abs(np.subtract(believed, machine)).max()) for _, _, believed, machine in still)
    print(f"the controller's position against the machine's: {apart:.3f} mm apart at worst, in {len(still)} reports at rest")
    if apart > TOLERANCE:
        failures.append("the machine is not where the controller believes")
    print(f"the needle against the middle of the vessel it fills: {off:.3f} mm at worst")
    if off > TOLERANCE:
        failures.append("the needle was not over the middle")
    print(f"the robot runs into: {', '.join(sorted(touched)) or 'nothing'}")
    if touched:
        failures.append("the robot went through something")
    for name, dose in DOSES.items():
        got = scene.volumes[name]
        print(f"{name}: {got / 1000:.3f} mL of {dose / 1000:g}")
        if abs(got - dose) > 0.001 * dose:
            failures.append(f"the {name} did not get its dose")
    total = sum(scene.volumes.values()) + scene.held
    print(f"spilt: {scene.volumes['spilt'] / 1000:.3f} mL; in total {total / 1000:.3f} mL of {STOCK / 1000:g}")
    if scene.volumes["spilt"] or abs(total - STOCK) > 1:
        failures.append("liquid was lost")
    return failures


if __name__ == "__main__":
    commands = {"watch": watch, "run": run}
    if len(sys.argv) != 2 or sys.argv[1] not in commands:
        sys.exit(f"usage: gantry.py {'|'.join(commands)}")
    commands[sys.argv[1]]()
