"""Runs the pipetting move on URSim and writes what the arm did to out/<arm>.csv."""

import csv
import time

from arm import chosen
from robot import PLAYING, go_home, power_on, script, send, stream
from scene import HERE

LIMIT = 120  # seconds


def main() -> None:
    arm = chosen()
    power_on()
    go_home(arm)
    path = HERE / f"out/{arm.name}.csv"
    path.parent.mkdir(exist_ok=True)
    rows, started, begun = [], False, time.monotonic()
    states = stream()
    next(states)
    send(script(arm))
    for state in states:
        playing = state.runtime_state == PLAYING
        started |= playing
        if started:
            rows.append([state.timestamp, *state.actual_q, *state.actual_TCP_pose, state.actual_digital_output_bits & 1])
        if started and not playing:
            break
        if time.monotonic() - begun > LIMIT:
            raise TimeoutError("the move did not end")
    with path.open("w", newline="") as file:
        writer = csv.writer(file)
        writer.writerow(["time", *(f"q{i}" for i in range(6)), "x", "y", "z", "rx", "ry", "rz", "drawing"])
        writer.writerows([f"{value:.6f}" for value in row[:-1]] + [row[-1]] for row in rows)
    took = time.monotonic() - begun
    print(f"{len(rows)} samples, {rows[-1][0] - rows[0][0]:.1f} s of controller time in {took:.1f} s -> {path}")


if __name__ == "__main__":
    main()
