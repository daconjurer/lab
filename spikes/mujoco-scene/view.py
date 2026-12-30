"""A window that follows URSim, whatever moves it: capture.py, or a person at URSim's own screen.

On macOS run it with `mjpython`, which MuJoCo's viewer needs there.
"""

import threading
import time

import mujoco.viewer
import numpy as np

from arm import chosen
from robot import stream
from scene import Scene


def main() -> None:
    scene, latest = Scene(chosen()), []

    def follow() -> None:
        for state in stream():
            latest[:] = [state]

    threading.Thread(target=follow, daemon=True).start()
    with mujoco.viewer.launch_passive(scene.model, scene.data, show_left_ui=False, show_right_ui=False) as viewer:
        viewer.cam.lookat[:] = (-0.05, -0.3, 0.2)
        viewer.cam.distance, viewer.cam.azimuth, viewer.cam.elevation = 1.5, 80, -25
        while viewer.is_running():
            if latest:
                state = latest[0]
                drawing = bool(state.actual_digital_output_bits & 1)
                if drawing and scene.held == 0 and scene.well() == "plate_1/A1":
                    scene.reset()  # a new run starts with full wells
                with viewer.lock():
                    try:
                        scene.update(state.timestamp, np.array(state.actual_q), drawing)
                    except RuntimeError:
                        scene.held = 0.0  # moved by hand with liquid in the tip
                viewer.sync()
            time.sleep(1 / 60)


if __name__ == "__main__":
    main()
