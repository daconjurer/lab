"""Draws out/capture.csv as out/scene.mp4, and checks that the scene matches what URSim reported."""

import subprocess
import sys
import time

import mujoco
import numpy as np

from scene import FILLED, HEIGHT, HERE, VOLUME, WELLS, WIDTH, Scene

FPS = 30
TOLERANCE = 0.0005  # metres


def check(rows: np.ndarray, exact_links: bool) -> tuple[float, dict[str, float], set[str]]:
    """The largest distance between the scene's tip and URSim's, the volumes at the end, and what the arm ran into."""
    scene, worst, touched = Scene(exact_links), 0.0, set()
    for row in rows:
        scene.update(row[0], row[1:7], bool(row[13]))
        worst = max(worst, float(np.linalg.norm(scene.tip - row[7:10])))
        touched |= scene.touching()
    return worst, scene.volumes, touched


def main() -> None:
    rows = np.loadtxt(HERE / "out/capture.csv", delimiter=",", skiprows=1)
    # The first samples come before the program sets the pipette as the tool, so their pose is the flange's.
    scene = Scene()
    for skip, row in enumerate(rows[:50]):
        scene.update(row[0], row[1:7], drawing=False)
        if np.linalg.norm(scene.tip - row[7:10]) < 0.01:
            break
    rows = rows[skip:]

    failures = []
    rounded, _, _ = check(rows, exact_links=False)
    worst, volumes, touched = check(rows, exact_links=True)
    print(f"tip against URSim: {worst * 1000:.3f} mm at worst ({rounded * 1000:.2f} mm with Menagerie's rounded links)")
    if worst > TOLERANCE:
        failures.append("the tip is not where URSim says")
    print(f"the arm runs into: {', '.join(sorted(touched)) or 'nothing'}")
    if touched:
        failures.append("the arm went through something")
    for well in WELLS:
        left, moved = volumes[f"plate_1/{well}"], volumes[f"plate_2/{well}"]
        print(f"{well}: {left:.1f} µL left, {moved:.1f} µL moved")
        if abs(moved - VOLUME) > 0.01 or abs(left + moved - FILLED) > 0.01:
            failures.append(f"{well} did not get its volume")

    times = np.arange(rows[0][0], rows[-1][0], 1 / FPS)
    path = HERE / "out/scene.mp4"
    encoder = subprocess.Popen(
        ["ffmpeg", "-y", "-loglevel", "error", "-f", "rawvideo", "-pix_fmt", "rgb24", "-s", f"{WIDTH}x{HEIGHT}",
         "-r", str(FPS), "-i", "-", "-c:v", "libx264", "-crf", "20", "-pix_fmt", "yuv420p", str(path)],
        stdin=subprocess.PIPE,
    )
    begun, sample, blank = time.monotonic(), 0, 0
    scene = Scene()
    inset_w, inset_h = WIDTH // 3 // 2 * 2, HEIGHT // 3 // 2 * 2
    with mujoco.Renderer(scene.model, HEIGHT, WIDTH) as wide, mujoco.Renderer(scene.model, inset_h, inset_w) as close:
        for at in times:
            # Every sample goes through the scene, so no plunger movement is missed between two frames.
            while sample < len(rows) and rows[sample][0] <= at:
                scene.update(rows[sample][0], rows[sample][1:7], bool(rows[sample][13]))
                sample += 1
            wide.update_scene(scene.data, "bench")
            frame = wide.render().copy()
            close.update_scene(scene.data, "tip")
            frame[-18 - inset_h : -14, 14 : 18 + inset_w] = 40  # a border
            frame[-16 - inset_h : -16, 16 : 16 + inset_w] = close.render()
            blank += frame.std() < 5
            encoder.stdin.write(frame.tobytes())
    encoder.stdin.close()
    if encoder.wait():
        failures.append("ffmpeg failed")
    if blank:
        failures.append(f"{blank} blank frames")
    print(f"{len(times)} frames at {len(times) / (time.monotonic() - begun):.0f} frames/s -> {path}")
    if failures:
        sys.exit("FAILED: " + "; ".join(failures))
    print("all checks passed")


if __name__ == "__main__":
    main()
