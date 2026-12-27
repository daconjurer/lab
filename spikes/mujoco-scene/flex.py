"""The simulated Flex: `view` follows it in a window, `run` carries out flex_transfer.py on it and checks the result.

On macOS `view` needs `mjpython`. `run` writes what the motors did to out/flex.jsonl and draws it as out/flex.mp4.
"""

import json
import socket
import subprocess
import sys
import threading
import time
import urllib.request
from collections.abc import Iterator

import mujoco
import numpy as np

from flex_scene import FILLED, WELLS, FlexScene
from scene import HEIGHT, HERE, WIDTH

SERVER = "http://127.0.0.1:31950"
FPS, VOLUME, LIMIT = 30, 200.0, 180
TOLERANCE = 0.0005  # metres


def positions() -> Iterator[dict]:
    """The motors' positions, about 100 times a second."""
    with socket.create_connection(("127.0.0.1", 31951), 5) as connection, connection.makefile() as lines:
        for line in lines:
            state = json.loads(line)
            if state["axes"]:
                yield state


def call(method: str, path: str, data: dict | None = None) -> dict:
    headers = {"opentrons-version": "*", "content-type": "application/json"}
    body = None if data is None else json.dumps({"data": data}).encode()
    request = urllib.request.Request(SERVER + path, method=method, headers=headers, data=body)
    with urllib.request.urlopen(request, timeout=30) as reply:
        return json.load(reply)["data"]


def view() -> None:
    import mujoco.viewer

    scene, latest = FlexScene(), []

    def follow() -> None:
        for state in positions():
            latest.append(state)

    threading.Thread(target=follow, daemon=True).start()
    with mujoco.viewer.launch_passive(scene.model, scene.data, show_left_ui=False, show_right_ui=False) as viewer:
        viewer.cam.lookat[:] = (0.23, 0.2, 0.15)
        viewer.cam.distance, viewer.cam.azimuth, viewer.cam.elevation = 1.3, 75, -25
        while viewer.is_running():
            with viewer.lock():
                while latest:
                    state = latest.pop(0)
                    # The first tip of a new run: put everything back.
                    if state["tip"] and not scene.length and scene.volumes[f"target/{WELLS[-1]}"] > 1:
                        scene.reset()
                    scene.update(state["axes"], state["tip"])
            viewer.sync()
            time.sleep(1 / 60)


def run() -> None:
    upload = ["curl", "-sf", "-H", "opentrons-version: *", "-F", f"files=@{HERE / 'flex_transfer.py'}", f"{SERVER}/protocols"]
    protocol = json.loads(subprocess.check_output(upload))["data"]["id"]
    run_id = call("POST", "/runs", {"protocolId": protocol})["id"]
    rows, done = [], threading.Event()

    def record() -> None:
        for state in positions():
            rows.append(state)
            if done.is_set():
                return

    recorder = threading.Thread(target=record)
    recorder.start()
    begun = time.monotonic()
    call("POST", f"/runs/{run_id}/actions", {"actionType": "play"})
    try:
        while (status := call("GET", f"/runs/{run_id}")["status"]) not in ("succeeded", "failed", "stopped"):
            if time.monotonic() - begun > LIMIT:
                raise TimeoutError(status)
            time.sleep(0.5)
    finally:
        done.set()
        recorder.join()
    print(f"{status} in {time.monotonic() - begun:.1f} s, {len(rows)} positions")
    (HERE / "out").mkdir(exist_ok=True)
    (HERE / "out/flex.jsonl").write_text("".join(json.dumps(row) + "\n" for row in rows))
    failures = [] if status == "succeeded" else [f"the run {status}"]

    commands = [call("GET", f"/runs/{run_id}/commands/{c['id']}") for c in call("GET", f"/runs/{run_id}/commands?cursor=0&pageLength=200")]
    scene, ends, touched = FlexScene(), [], set()
    for number, row in enumerate(rows):
        scene.update(row["axes"], row["tip"])
        ends.append(scene.end.copy())
        if number % 5 == 0:  # 20 times a second
            touched |= scene.touching()
    ends, worst = np.array(ends), 0.0
    strokes = [c for c in commands if c["commandType"] in ("aspirate", "dispense")]
    for stroke in strokes:
        at = np.array([stroke["result"]["position"][axis] for axis in "xyz"]) / 1000
        worst = max(worst, float(np.linalg.norm(ends - at, axis=1).min()))
    print(f"tip against the server's position in {len(strokes)} strokes: {worst * 1000:.3f} mm at worst")
    if worst > TOLERANCE or len(strokes) != 2 * len(WELLS):
        failures.append("the tip is not where the server says")
    print(f"the robot runs into: {', '.join(sorted(touched)) or 'nothing'}")
    if touched:
        failures.append("the robot went through something")
    for well in WELLS:
        left, moved = scene.volumes[f"source/{well}"], scene.volumes[f"target/{well}"]
        print(f"{well}: {left:.1f} µL left, {moved:.1f} µL moved, from the plunger's travel")
        if abs(moved - VOLUME) > 0.005 * VOLUME or abs(left + moved - FILLED) > 0.005 * VOLUME:
            failures.append(f"{well} did not get its volume")
    render(rows)
    if failures:
        sys.exit("FAILED: " + "; ".join(failures))
    print("all checks passed")


def render(rows: list[dict]) -> None:
    path, scene, sample = HERE / "out/flex.mp4", FlexScene(), 0
    encoder = subprocess.Popen(
        ["ffmpeg", "-y", "-loglevel", "error", "-f", "rawvideo", "-pix_fmt", "rgb24", "-s", f"{WIDTH}x{HEIGHT}",
         "-r", str(FPS), "-i", "-", "-c:v", "libx264", "-crf", "20", "-pix_fmt", "yuv420p", str(path)],
        stdin=subprocess.PIPE,
    )
    width, height = WIDTH // 3 // 2 * 2, HEIGHT // 3 // 2 * 2
    with mujoco.Renderer(scene.model, HEIGHT, WIDTH) as wide, mujoco.Renderer(scene.model, height, width) as close:
        for at in np.arange(rows[0]["time"], rows[-1]["time"], 1 / FPS):
            while sample < len(rows) and rows[sample]["time"] <= at:
                scene.update(rows[sample]["axes"], rows[sample]["tip"])
                sample += 1
            wide.update_scene(scene.data, "bench")
            frame = wide.render().copy()
            close.update_scene(scene.data, "close")
            frame[-18 - height : -14, 14 : 18 + width] = 40  # a border
            frame[-16 - height : -16, 16 : 16 + width] = close.render()
            encoder.stdin.write(frame.tobytes())
    encoder.stdin.close()
    encoder.wait()
    print(f"-> {path}")


if __name__ == "__main__":
    commands = {"view": view, "run": run}
    if len(sys.argv) != 2 or sys.argv[1] not in commands:
        sys.exit(f"usage: flex.py {'|'.join(commands)}")
    commands[sys.argv[1]]()
