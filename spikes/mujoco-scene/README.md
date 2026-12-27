# Spike: a lab scene that follows the simulated arm

**Question:** can MuJoCo show a robot arm moving liquid between two plates, following the joint positions of Universal Robots' own simulator, URSim?

**Answer:** yes, for a UR5e and a UR3e, on an ARM Mac and without a screen.
The tip in the scene is within 0.001 mm of where URSim says it is.
MuJoCo also catches what URSim does not: an arm that goes through the table.

## What is here

| Path | What it is |
|---|---|
| `ursim.sh` | Starts and stops URSim in Docker, reachable from this machine only, one arm at a time |
| `fetch.sh` | Fetches the dimensions and meshes of both arms from [Universal Robots' repository](https://github.com/UniversalRobots/Universal_Robots_ROS2_Description), BSD-3-Clause, at a pinned commit |
| `arm.py` | The arms, built from those files, and where each finds the plates |
| `scene.py` | The scene: arm, table, pipette, plates and liquid |
| `robot.py` | URSim: power, the pipetting move in URScript, and the stream of joint positions |
| `view.py` | A window that follows URSim live |
| `capture.py` | Runs the move and writes `out/<arm>.csv` |
| `render.py` | Draws that file as `out/<arm>.mp4`, and checks it |
| `assets/` | Opentrons' definition of the plate, `corning_96_wellplate_360ul_flat` version 5, Apache-2.0, unchanged, from [its repository](https://github.com/Opentrons/opentrons/tree/edge/shared-data/labware/definitions/2) |

## Run it

Needs Docker, `uv`, `ffmpeg` and `nc`.

```sh
./fetch.sh
./ursim.sh start ur3e              # or ur5e, the default everywhere
uv run mjpython view.py ur3e &     # the window; `python` instead of `mjpython` on Linux, not tried
uv run python capture.py ur3e      # the move
uv run python render.py ur3e       # the video and the checks
./ursim.sh stop
```

The window follows whatever moves the arm, so URSim's own screen at <http://localhost:6080/vnc.html> works too.

## Results

Run on 2026-12-27 on an M3 Max, with MuJoCo 4.2.0 and URSim 5.26.3.

The results are the same for both arms.

| Check | Result |
|---|---|
| Tip against the pose URSim reports, at worst | 0.001 mm |
| What the arm runs into | Nothing |
| Volume moved, three wells of 200 µL | 200 µL each, with the tip inside the right well |
| Frames per second at 1280x720 | 40 on the Mac, with the inset and the encoding; 8 in a Linux arm64 container with no GPU, without them (UR5e, from Menagerie's model) |
| URSim's clock | About 0.86 of real time, under emulation |

`render.py` exits non-zero if the tip is more than 0.5 mm off, the arm touches the table or a plate, a volume is wrong, or a frame is blank.

## What we learnt

- **Build the arm from Universal Robots' own files.** MuJoCo Menagerie has a UR5e and a UR10e but no UR3e, and it rounds the link lengths, which put the UR5e's tip up to 0.77 mm off. A real arm has its own calibration.
- **The scene's origin is the frame URSim calls its base,** which is turned by 180° from the `base_link` that ROS uses.
- **URSim knows nothing of the table.** The first version of this move drove the arm through it, and URSim finished without a complaint. The scene now reports it, but does not stop the arm.
- **URSim wakes the arm in a pose of its own.** On the UR3e it holds the pipette 10 mm below the table, so `capture.py` sends the arm home before it records.
- **Capture and render are separate**, since neither URSim nor a machine without a GPU keeps real time. The video runs at the robot's speed all the same.

## Known gaps

- **The volume is a stand-in.** The arm raises a digital output, and the scene fills the tip at a constant rate. `labsim`'s syringe pump replaces it once it is on `main` ([PR 55](https://github.com/daconjurer/lab/pull/55)).
- **Collisions are checked for the arm and its pipette,** against the table and the solid base of each plate, not against the walls of the wells or the arm itself.
- **The pipette is made of plain cylinders.** Opentrons' repository has only placeholder files for its pipettes.
- Nothing was compared with a real UR5e, and nothing was run on GitHub's runners.

## MuJoCo, Gazebo or Isaac Sim

Only MuJoCo was run. The rest is from the projects' documentation, except the conversion to Isaac Sim's format.

| | MuJoCo | Gazebo | Isaac Sim |
|---|---|---|---|
| Runs on this Mac | Yes, from a Python package | No official path found for its window; community builds exist | No: Windows or Linux with an NVIDIA RTX card, 16 GB of video memory at least in 6.0 |
| Without a screen | Yes, also with no GPU | Yes, on Linux | Not looked into |
| UR5e | Universal Robots' own files, BSD-3-Clause | UR's own package, BSD-3-Clause, inside a ROS 2 workspace | Included |
| Follows URSim | Yes, by setting the joints | Not tried; UR's package brings its own simulated controller, in place of URSim | Not tried |
| Looks | Plain | Not compared | The most realistic of the three |

**Moving to Isaac Sim later:** its importer uses `mujoco-usd-converter`, which converted the scene with Menagerie's UR5e, all 241 shapes and 6 joints.
The arms as they are built now were not converted.
Cameras and lights are not converted.
It needs Linux or Windows, and `tinyobjloader` 2.0.0rc13, since it fails with 2.0.1.
The result has not been opened in Isaac Sim, and following URSim would be written again.

**Decision (D81, 2026-12-27):** MuJoCo, for demos.
Gazebo is worth another look if the arm's driver ends up on ROS 2 (VS-769), and Isaac Sim if a demo needs realistic images.

Sources: [MuJoCo Menagerie](https://github.com/google-deepmind/mujoco_menagerie), [the arms' description](https://github.com/UniversalRobots/Universal_Robots_ROS2_Description), [UR's Gazebo package](https://github.com/UniversalRobots/Universal_Robots_ROS2_GZ_Simulation), [Gazebo rendering on macOS](https://github.com/gazebosim/gz-sim/issues/2877), [Isaac Sim's requirements](https://docs.isaacsim.omniverse.nvidia.com/6.0.0/installation/requirements.html), [its MuJoCo importer](https://docs.isaacsim.omniverse.nvidia.com/latest/importer_exporter/import_mjcf.html).
