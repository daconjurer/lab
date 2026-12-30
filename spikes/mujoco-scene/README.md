# Spike: a lab scene that follows simulated robots

**Question:** can MuJoCo draw robots that move liquid, each following its own controller, with no hardware?

**Answer:** yes, for three kinds of robot, on an ARM Mac and without a screen.

| Robot | Its controller | What it does here |
|---|---|---|
| Universal Robots UR5e or UR3e, a jointed arm | URSim, Universal Robots' own simulator | Moves 200 µL in each of three wells, between two 96-well plates |
| Opentrons Flex, an XYZ liquid handler | Opentrons' own robot server, changed to move in real time | Picks up tips and moves 200 µL in each of three wells, between two plates |
| A plain gantry of our own | grblHAL's firmware in its simulator, with limit switches added | Fills a beaker, a vial and a round flask through a needle |

The scene also catches what the controllers do not: a robot that goes through a table, a plate or a flask.

This is a demo and an experiment, not part of the product: nothing in the gateway or the drivers uses it.

## Run it

Needs Docker, `uv`, `ffmpeg`, `git`, `curl` and `nc`, and the internet the first time.
Nothing here depends on the rest of the repository, so a copy of this folder is enough.
Run every command from this folder.

Each robot has a script that starts its controller in Docker, a program that runs the move, and a window.
The gantry is the quickest to try, with the smallest download.

| Robot | Image size | Ports, on this machine only |
|---|---|---|
| Gantry | 0.1 GB, built the first time | 2323 |
| Flex | 1.4 GB, built the first time | 31950 and 31951 |
| UR5e or UR3e | 1.9 GB, downloaded | 29999, 30002, 30004 and 6080 |

The windows were tried on macOS only, where MuJoCo needs `mjpython`; on Linux, `python` should do.

### The gantry

```sh
./gantry.sh start
uv run mjpython gantry.py watch  # fills the vessels over and over in a window, until it is closed
uv run python gantry.py run      # or once, with the checks and the video out/gantry.mp4
./gantry.sh stop
```

Use `watch` or `run`, not both at once: the controller takes one connection.
It keeps one CPU core busy until it is stopped.

### The Opentrons Flex

```sh
./flex.sh start
uv run mjpython flex.py view &   # the window, which follows any run
uv run python flex.py run        # the transfer, the checks and the video out/flex.mp4
./flex.sh stop
```

### The UR5e and the UR3e

```sh
./fetch.sh                         # the arms' dimensions and meshes, once
./ursim.sh start ur3e              # or ur5e, the default everywhere
uv run mjpython view.py ur3e &     # the window
uv run python capture.py ur3e      # the move, recorded in out/ur3e.csv
uv run python render.py ur3e       # the checks and the video out/ur3e.mp4
./ursim.sh stop
```

The window follows whatever moves the arm, so URSim's own screen at <http://localhost:6080/vnc.html> works too.
`capture.py` may print that URSim's safety setup is not confirmed yet; the move runs all the same.

### In the window

Drag to turn, scroll to zoom, and drag with the right button to move.
Many letters switch a drawing option on or off, and pressing the same one again undoes it.
Closing and opening the window resets everything.

## How it works

1. **The controller moves the robot.** It plans the motion and reports where the joints are.
2. **The scene only follows.** It sets the joints to what was reported, and MuJoCo draws them. No physics is simulated, and nothing goes back to the controller.
3. **Liquid is a volume, drawn as a level.** It moves when a piston does, and only into the vessel the tip is in.
4. **The checks follow the same recording,** so they see what the video shows. `render.py`, `flex.py run` and `gantry.py run` exit non-zero if the tip is not where the controller says, the robot runs into something, or a volume is wrong.

### Change it

- **The gantry's doses:** `DOSES` in `gantry.py`.
- **The gantry's vessels:** `VESSELS` in `gantry_scene.py`. A vessel is the radius of its wall at each height, so any round shape works, and its level and collisions follow from that.
- **The gantry's tool:** `NEEDLE` in `gantry_scene.py`, a list of cylinders. Only the needle was tried.
- **The Flex's transfer:** `flex_transfer.py`, an ordinary Opentrons protocol. The scene knows only one tip rack and two plates, in the slots of `PLACES` in `flex_scene.py`.
- **The arm's plates and home:** `ARMS` in `arm.py`; the move itself is in `robot.py`.

## What is here

| Path | What it is |
|---|---|
| `gantry.sh` | Builds, starts and stops the gantry's controller |
| `grbl_machine.patch` | Gives grblHAL's simulator limit switches, and reports where the machine really is |
| `gantry.py`, `gantry_scene.py` | The gantry's driver, window and checks, and its scene |
| `flex.sh` | Builds, starts and stops the simulated Flex |
| `flex_sim.py` | Runs in the Flex's container: makes its simulator take the time a real move does, and streams its motors' positions |
| `flex_transfer.py` | The Flex's transfer |
| `flex.py`, `flex_scene.py` | The Flex's window, run and checks, and its scene |
| `ursim.sh` | Starts and stops URSim, one arm at a time |
| `fetch.sh` | Fetches Universal Robots' dimensions and meshes into `ur_description/` |
| `arm.py`, `scene.py` | The arms, and the scene around them |
| `robot.py` | Talks to URSim: power, the move in URScript, and the stream of joint positions |
| `view.py`, `capture.py`, `render.py` | The arm's window, its run, and its checks and video |
| `film.py` | Writes the Flex's and the gantry's videos |
| `assets/` | Opentrons' definitions of the plate, the tip rack and the pipette's calibration |
| `out/` | Recordings and videos, not committed |

## Results

Run between 2026-12-27 and 2026-12-30 on an M3 Max, with MuJoCo 4.2.0, URSim 5.26.3, Opentrons at `e17f591` and grblHAL's simulator at `e95f5c0`.
The UR5e, the Flex and the gantry were also run from a copy of this folder alone, with the Flex's and the gantry's images built from scratch.

| Check | UR5e and UR3e | Flex | Gantry |
|---|---|---|---|
| Position | Tip within 0.001 mm of URSim's | Tip within 0.001 mm of the server's, in six strokes | Machine within one motor step, 0.013 mm, of the controller's, at rest |
| What the robot runs into | Nothing | Nothing | Nothing |
| Volumes | 200 µL in each well | 199.9 µL of 200 in each well | 25, 8 and 18 mL as asked, nothing spilt |
| Where the volume comes from | A constant rate while the arm signals | The plunger's position and Opentrons' calibration | The piston's position |

**The checks can fail.**
The arm's caught two real mistakes: a move through the table, and a start below it.
The gantry's fail when its recording is moved 8 mm sideways, 25 mm down, or 1 mm away from the controller's position.

**Speed:** 40 frames a second at 1280x720 on the Mac, with the inset and the encoding.
A Linux arm64 container with no GPU drew 8, without them, with an earlier model of the UR5e.
URSim runs at about 0.86 of real time, under emulation.

## What we learnt

### The arms

- **Build the arm from Universal Robots' own files.** MuJoCo Menagerie has a UR5e and a UR10e but no UR3e, and it rounds the link lengths, which put the UR5e's tip up to 0.77 mm off. A real arm has its own calibration.
- **The scene's origin is the frame URSim calls its base,** which is turned by 180° from the `base_link` that ROS uses.
- **URSim knows nothing of the table.** The first version of this move drove the arm through it, and URSim finished without a complaint. The scene reports it, but does not stop the arm.
- **URSim wakes the arm in a pose of its own.** On the UR3e it holds the pipette 10 mm below the table, so `capture.py` sends the arm home before it records.
- **Capture and render are separate,** since neither URSim nor a machine without a GPU keeps real time. The video runs at the robot's speed all the same.

### The Flex

- **Its simulator has no motion of its own.** It jumps to each target, and the transfer takes 0.2 s. `flex_sim.py` replaces the jump with the motion planner the real robot uses, with its own speed and acceleration limits, and the same transfer takes about 65 s.
- **It brings the most:** pipettes, tips, labware, safe heights and volumes are all Opentrons'.
- **It is bound to its own pipettes and labware,** which is why there is a gantry too.

### The gantry

- **The simulator could not home:** it has no limit switches, so it searched for ever. `grbl_machine.patch` adds them, and reports the machine's real position, counted from the step pulses.
- **grblHAL reports nothing while it homes** unless `$10` asks for it.
- **Homing the pump pushes out what the syringe holds,** wherever the needle is. The simulated machine wakes up with an empty syringe; a real one would have to home over a waste vessel.
- **It refuses a move beyond its travel,** but knows nothing of the glassware, so safe heights are the driver's job.

## Known gaps

- **Nothing was compared with a real robot,** and nothing was run on GitHub's runners.
- **Two volumes are stand-ins.** The arm's scene fills the tip at a constant rate, and the gantry's pump is a 10 mL syringe with check valves on the controller's fourth axis. `labsim`'s simulated Tricontinent C3000MP could replace both.
- **Collisions are checked, not avoided,** and not everywhere: the arm is not checked against itself or the walls of the wells, and the gantry's tubes are only drawn.
- **Shapes drawn by us:** the arm's pipette, the Flex and the whole gantry. The gantry's vessels have typical dimensions, and not a maker's.
- **The Flex's timing between steps is ours,** and it homes as a plain move. `flex_sim.py` replaces functions inside Opentrons' code, so a new version of theirs may break it.
- **Two base images are not pinned:** `uv`'s for the Flex and Debian's for the gantry. Everything else is, at a commit, a version or in `uv.lock`.

## Other XYZ robots

| Candidate | Runs without hardware | Motion to follow | Licence | Tried |
|---|---|---|---|---|
| **Opentrons Flex** | Docker, native on ARM | Only with `flex_sim.py` | Apache-2.0 | Yes |
| **[grblHAL simulator](https://github.com/grblHAL/Simulator)** | Docker, native on ARM, 3 MB of memory and one full CPU core | Yes: real firmware, its position over TCP while it moves | GPL-3.0 | Yes, with four axes |
| [Zaber virtual devices](https://software.zaber.com/motion-library/docs/guides/product_specific/virtual_device/) | In Zaber's cloud, not in Docker | Yes, says Zaber: the same firmware as the real device | Closed | No |
| [PI's PIVirtualMove](https://www.physikinstrumente.com/en/products/software-suite/simulation-emulation) | A virtual machine; for hexapods and PI's controllers | Not looked into | Closed | No |
| [LinuxCNC](https://github.com/LinuxCNC/linuxcnc) | Not looked into | Not looked into | GPL-2.0 | No |
| igus, Festo, Bosch Rexroth, Hamilton, Tecan | No public simulator of the controller found | - | - | No |

**Chosen (D83): both of the first two.**
The Flex is the ready-made liquid handler, and grblHAL drives a gantry of our own for other tools and vessels.
Another open design could give the gantry a real machine's shape: [Jubilee](https://github.com/machineagency/jubilee), under CC BY 4.0, was found but not tried.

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

**Decision (D82, 2026-12-27):** MuJoCo, for demos.
Gazebo is worth another look if the arm's driver ends up on ROS 2 (VS-769), and Isaac Sim if a demo needs realistic images.

## Licences and sources

| What | Licence | Kept here |
|---|---|---|
| [Opentrons' definitions](https://github.com/Opentrons/opentrons/tree/edge/shared-data) in `assets/` | Apache-2.0, in `assets/LICENSE-opentrons` | Yes, unchanged |
| [Opentrons' robot server](https://github.com/Opentrons/opentrons) | Apache-2.0 | No, fetched by `flex.sh` |
| `grbl_machine.patch`, which changes [grblHAL's simulator](https://github.com/grblHAL/Simulator) | GPL-3.0-or-later | The patch only; the simulator is fetched by `gantry.sh`. Publishing the image it builds would mean offering its source |
| [Universal Robots' description of the arms](https://github.com/UniversalRobots/Universal_Robots_ROS2_Description) | BSD-3-Clause | No, fetched by `fetch.sh` |
| [URSim](https://hub.docker.com/r/universalrobots/ursim_e-series) | Universal Robots' own terms, not looked into here | No, downloaded by Docker |

For the comparison: [MuJoCo Menagerie](https://github.com/google-deepmind/mujoco_menagerie), [UR's Gazebo package](https://github.com/UniversalRobots/Universal_Robots_ROS2_GZ_Simulation), [Gazebo rendering on macOS](https://github.com/gazebosim/gz-sim/issues/2877), [Isaac Sim's requirements](https://docs.isaacsim.omniverse.nvidia.com/6.0.0/installation/requirements.html) and [its MuJoCo importer](https://docs.isaacsim.omniverse.nvidia.com/latest/importer_exporter/import_mjcf.html).
