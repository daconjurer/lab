"""Writes a scene as a video: the bench, with a close view of the tool in a corner."""

import subprocess
from collections.abc import Iterable
from pathlib import Path

import mujoco

from scene import HEIGHT, WIDTH

FPS = 30


def film(path: Path, model: mujoco.MjModel, data: mujoco.MjData, frames: Iterable) -> None:
    """Draws one frame each time `frames` has moved the scene on. The model needs the cameras `bench` and `close`."""
    encoder = subprocess.Popen(
        ["ffmpeg", "-y", "-loglevel", "error", "-f", "rawvideo", "-pix_fmt", "rgb24", "-s", f"{WIDTH}x{HEIGHT}",
         "-r", str(FPS), "-i", "-", "-c:v", "libx264", "-crf", "20", "-pix_fmt", "yuv420p", str(path)],
        stdin=subprocess.PIPE,
    )
    width, height = WIDTH // 3 // 2 * 2, HEIGHT // 3 // 2 * 2
    with mujoco.Renderer(model, HEIGHT, WIDTH) as wide, mujoco.Renderer(model, height, width) as close:
        for _ in frames:
            wide.update_scene(data, "bench")
            frame = wide.render().copy()
            close.update_scene(data, "close")
            frame[-18 - height : -14, 14 : 18 + width] = 40  # a border
            frame[-16 - height : -16, 16 : 16 + width] = close.render()
            encoder.stdin.write(frame.tobytes())
    encoder.stdin.close()
    if encoder.wait():
        raise RuntimeError("ffmpeg failed")
    print(f"-> {path}")
