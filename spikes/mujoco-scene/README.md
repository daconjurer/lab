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
| `flex.sh` | Starts and stops the simulated Opentrons Flex in Docker, building its image the first time |
| `flex_sim.py` | Runs in that container: makes the Flex's simulator take the time a real move does, and streams its motors' positions |
| `flex_transfer.py` | The Flex's transfer, an ordinary Opentrons protocol |
| `flex_scene.py`, `flex.py` | The Flex's scene, and its window, run, checks and video |
| `gantry.sh` | Builds, starts and stops the grblHAL simulator, the gantry's controller, in Docker |
| `grbl_machine.patch` | Gives that simulator limit switches and reports where the machine is; GPL-3.0-or-later, like grblHAL |
| `gantry_scene.py`, `gantry.py` | The gantry's scene with its glassware and pump, and its driver, window, checks and video |
| `film.py` | Writes a scene as a video |
| `assets/` | Opentrons' definitions of the plate, the tip rack and the pipette's calibration, Apache-2.0, unchanged, from [its repository](https://github.com/Opentrons/opentrons/tree/edge/shared-data) |

## Run it

Needs Docker, `uv`, `ffmpeg`, `git`, `curl` and `nc`, and the internet the first time.
Nothing here depends on the rest of the repository: all three simulators were run from a copy of this folder alone, with the images built from scratch.

```sh
./fetch.sh
./ursim.sh start ur3e              # or ur5e, the default everywhere
uv run mjpython view.py ur3e &     # the window; `python` instead of `mjpython` on Linux, not tried
uv run python capture.py ur3e      # the move
uv run python render.py ur3e       # the video and the checks
./ursim.sh stop
```

The window follows whatever moves the arm, so URSim's own screen at <http://localhost:6080/vnc.html> works too.

For the Flex, an XYZ robot:

```sh
./flex.sh start
uv run mjpython flex.py view &
uv run python flex.py run     # the transfer, the checks and the video
./flex.sh stop
```

For the gantry that carries any tool:

```sh
./gantry.sh start
uv run python gantry.py run      # fills the vessels once, with the checks and the video
uv run mjpython gantry.py watch  # or over and over, in a window; one of the two at a time
./gantry.sh stop
```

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

## An XYZ robot: the Opentrons Flex

Run on 2026-12-27, from Opentrons' source at `e17f591`.

- **It runs without hardware,** natively on an ARM Mac: their robot server, over HTTP, with its own pipettes.
- **Its simulator has no motion of its own.** It jumps to each target, and a transfer of three wells takes 0.2 s. `flex_sim.py` replaces the jump with the motion planner the real robot uses, with its own speed and acceleration limits, and the same transfer takes about 65 s.
- **The tip is where the server says** in all six strokes, to within 0.001 mm.
- **It runs into nothing:** the gantry, both pipettes and the tip, against the deck, the frame, the rack, the plates, the walls of the wells and the trash bin.
- **The volume comes from the plunger's position,** through Opentrons' own calibration: 199.9 µL of 200 in each well.

**What is ours and not Opentrons':** the timing between steps, homing as a plain move, and the shapes, which are drawn by hand.
`flex_sim.py` replaces functions inside their code, so a new version of theirs may break it; the commit is pinned.
Timing was not compared with a real Flex.

### Other XYZ robots

| Candidate | Runs without hardware | Motion to follow | Licence | Tried |
|---|---|---|---|---|
| **Opentrons Flex** | Docker, native on ARM | Only with `flex_sim.py` | Apache-2.0 | Yes |
| **[grblHAL simulator](https://github.com/grblHAL/Simulator)** | Docker, native on ARM, 3 MB of memory and one full CPU core | Yes: real firmware, its position over TCP while it moves | GPL-3.0 | Yes, one move of three axes |
| [Zaber virtual devices](https://software.zaber.com/motion-library/docs/guides/product_specific/virtual_device/) | In Zaber's cloud, not in Docker | Yes, says Zaber: the same firmware as the real device | Closed | No |
| [PI's PIVirtualMove](https://www.physikinstrumente.com/en/products/software-suite/simulation-emulation) | A virtual machine; for hexapods and PI's controllers | Not looked into | Closed | No |
| [LinuxCNC](https://github.com/LinuxCNC/linuxcnc) | Not looked into | Not looked into | GPL-2.0 | No |
| igus, Festo, Bosch Rexroth, Hamilton, Tecan | No public simulator of the controller found | - | - | No |

grblHAL is the closest to URSim: the controller moves by itself and the scene only follows.
It is a bare controller for three axes, so the pipette, the deck and the robot around it would be ours.
The Flex is a real liquid handler, with its own pipettes, labware and protocols.
**Chosen: both.** The Flex is the ready-made liquid handler, and grblHAL drives a gantry of our own for everything else.

## A flexible gantry on grblHAL

Run on 2026-12-30, with the simulator at `e95f5c0`.

A plain gantry with a needle fills a beaker, a vial and a round flask from a bottle, through a syringe pump on the controller's fourth axis.
The controller is grblHAL's own firmware, and the scene draws the machine that its step pulses move.

| Check | Result |
|---|---|
| The controller's position against the simulated machine's, at rest | Within one motor step, 0.013 mm |
| What the robot runs into, with the walls and necks of the vessels | Nothing |
| Doses of 25, 8 and 18 mL | 25.000, 8.000 and 18.000 mL, nothing spilt, and the total unchanged |

Moving the recorded run 8 mm sideways, 25 mm down, or 1 mm off the controller's position makes the checks fail.

- **The simulator could not home:** it has no limit switches, so it searched for ever. `grbl_machine.patch` adds them, 150, 100 and 60 mm from where the machine wakes up. It also reports the machine's real position, counted from the step pulses.
- **grblHAL reports nothing while it homes** unless `$10` asks for it.
- **Homing the pump pushes out what the syringe holds,** wherever the needle is. The simulated machine wakes up with an empty syringe; a real one would have to home over a waste vessel.
- **It refuses a move beyond its travel,** but knows nothing of the glassware.
- **A tool is a list of cylinders** in `gantry_scene.py`, and a vessel is a profile of its wall, so both can be replaced. Only the needle was tried.

**What is ours:** the machine's shape and speeds, and the vessels, which have typical dimensions and not a maker's.
The pump stands in for the Tricontinent pump: a 10 mL syringe with check valves.
The tubes are drawn, but not checked for collisions, and no liquid is held in them.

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
