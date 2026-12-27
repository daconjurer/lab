"""The lab scene: a UR5e with a pipette, two 96-well plates, and the liquid in them.

The world frame is the base frame URSim reports poses in. Lengths are in metres and volumes in µL.
"""

import json
from pathlib import Path

import mujoco
import numpy as np

HERE = Path(__file__).parent
WIDTH, HEIGHT = 1280, 720

VOLUME = 200.0  # moved per transfer
RATE = 150.0  # µL per second of controller time
FILLED = 300.0  # in each source well at the start
WELLS = ["A1", "B1", "C1"]  # each is moved from plate_1 to the same well of plate_2
PLATES = {"plate_1": (-0.30, -0.45), "plate_2": (0.10, -0.45)}  # the corner nearest the origin of the definition

TIP_REACH = 0.16  # from the flange to the end of the tip
TIP_RADIUS = 0.0025  # inside

LABWARE = json.loads((HERE / "assets/corning_96_wellplate_360ul_flat.json").read_text())
PLATE_SIZE = np.array([LABWARE["dimensions"][f"{axis}Dimension"] for axis in "xyz"]) / 1000
WELL_RADIUS = LABWARE["wells"]["A1"]["diameter"] / 2000
WELL_DEPTH = LABWARE["wells"]["A1"]["depth"] / 1000

# Menagerie rounds the link lengths. These are UR's own, from ur_description's config/ur5e/default_kinematics.yaml.
# The model splits UR's 0.1333 m sideways offset over three links (0.138 - 0.131 + 0.1263).
LINKS = {
    "shoulder_link": (0, 0, 0.1625),
    "wrist_1_link": (0, 0, 0.3922),
    "wrist_2_link": (0, 0.1263, 0),
    "wrist_3_link": (0, 0, 0.0997),
}
FLANGE = (0, 0.0996, 0)

BOX, CYLINDER = mujoco.mjtGeom.mjGEOM_BOX, mujoco.mjtGeom.mjGEOM_CYLINDER
LIQUID = (0.10, 0.45, 0.95, 0.9)


def well_bottom(plate: str, well: str) -> np.ndarray:
    """The centre of a well's floor."""
    at = LABWARE["wells"][well]
    return np.array([*PLATES[plate], 0]) + np.array([at["x"], at["y"], at["z"]]) / 1000


def describe(exact_links: bool = True) -> mujoco.MjSpec:
    """Describes the scene; without `exact_links` the arm keeps Menagerie's rounded lengths, to compare."""
    spec = mujoco.MjSpec.from_file(str(HERE / "menagerie/universal_robots_ur5e/ur5e.xml"))
    world = spec.worldbody

    def geom(body, kind, pos, size, rgba, name="", solid=False):
        body.add_geom(name=name, type=kind, pos=pos, size=size, rgba=rgba, contype=solid, conaffinity=solid)

    if exact_links:
        for name, pos in LINKS.items():
            spec.body(name).pos = pos
        spec.site("attachment_site").pos = FLANGE

    # The table's top is z = 0, where the arm is mounted.
    geom(world, BOX, (0, -0.3, -0.02), (0.7, 0.6, 0.02), (0.86, 0.87, 0.88, 1), "table", solid=True)
    geom(world, mujoco.mjtGeom.mjGEOM_PLANE, (0, 0, -0.75), (5, 5, 0.1), (0.35, 0.38, 0.42, 1))
    for x in (-0.65, 0.65):
        for y in (-0.85, 0.25):
            geom(world, BOX, (x, y, -0.395), (0.025, 0.025, 0.355), (0.4, 0.42, 0.45, 1))
    spec.add_texture(
        name="sky", type=mujoco.mjtTexture.mjTEXTURE_SKYBOX, builtin=mujoco.mjtBuiltin.mjBUILTIN_GRADIENT,
        rgb1=(0.75, 0.82, 0.9), rgb2=(0.35, 0.42, 0.5), width=256, height=1536,
    )
    world.add_light(pos=(-0.8, -1.5, 2), dir=(0.4, 0.6, -1), diffuse=(0.7, 0.7, 0.7), castshadow=True)
    spec.visual.headlight.ambient = (0.35, 0.35, 0.35)
    spec.visual.global_.offwidth, spec.visual.global_.offheight = WIDTH, HEIGHT
    spec.visual.map.znear = 0.005

    for plate, corner in PLATES.items():
        centre = np.array([*corner, 0]) + PLATE_SIZE / 2
        floor = LABWARE["wells"]["A1"]["z"] / 1000
        geom(world, BOX, (*centre[:2], floor / 2), (*PLATE_SIZE[:2] / 2, floor / 2), (0.95, 0.95, 0.97, 1), plate, solid=True)
        for well in LABWARE["wells"]:
            bottom = well_bottom(plate, well)
            half = WELL_DEPTH / 2
            geom(world, CYLINDER, bottom + (0, 0, half), (WELL_RADIUS + 0.0006, half, 0), (0.8, 0.88, 0.95, 0.25))
        for well in WELLS:
            geom(world, CYLINDER, well_bottom(plate, well), (WELL_RADIUS, 1e-4, 0), LIQUID, f"{plate}/{well}")

    # The pipette's z axis is the flange's, out of the arm.
    pipette = spec.body("wrist_3_link").add_body(name="pipette", pos=spec.site("attachment_site").pos, quat=(-1, 1, 0, 0))
    geom(pipette, CYLINDER, (0, 0, 0.005), (0.032, 0.005, 0), (0.2, 0.2, 0.22, 1))
    geom(pipette, CYLINDER, (0, 0, 0.055), (0.014, 0.045, 0), (0.93, 0.93, 0.95, 1))
    geom(pipette, CYLINDER, (0, 0, 0.104), (0.006, 0.006, 0), (0.2, 0.45, 0.7, 1))
    geom(pipette, CYLINDER, (0, 0, 0.130), (TIP_RADIUS + 0.0005, 0.020, 0), (0.9, 0.95, 1, 0.35))
    geom(pipette, CYLINDER, (0, 0, 0.155), (0.001, 0.005, 0), (0.9, 0.95, 1, 0.5))
    geom(pipette, CYLINDER, (0, 0, 0.150), (TIP_RADIUS, 1e-4, 0), LIQUID, "held")
    pipette.add_site(name="tip", pos=(0, 0, TIP_REACH), size=(1e-4, 0, 0))

    world.add_camera(name="bench", pos=(-0.1, -1.35, 0.75), xyaxes=(1, 0, 0, 0, 0.45, 0.89), fovy=45)
    # Rides with the pipette, 0.2 m in front of the tip and 0.08 m above it.
    pipette.add_camera(name="tip", pos=(0, 0.2, TIP_REACH - 0.08), xyaxes=(1, 0, 0, 0, -0.371, -0.928), fovy=28)
    return spec


class Scene:
    """The scene at one moment: follows the arm's joints, and keeps the volume in each well and in the tip."""

    def __init__(self, exact_links: bool = True) -> None:
        self.model = describe(exact_links).compile()
        self.data = mujoco.MjData(self.model)
        self.time: float | None = None
        self.reset()

    def reset(self) -> None:
        """Fills the source wells and empties the rest."""
        self.held = 0.0
        self.volumes = {f"{p}/{w}": FILLED if p == "plate_1" else 0.0 for p in PLATES for w in WELLS}

    @property
    def tip(self) -> np.ndarray:
        """Where the end of the tip is."""
        return self.data.site("tip").xpos

    def well(self) -> str | None:
        """The well the tip is in, if any."""
        for name in self.volumes:
            offset = self.tip - well_bottom(*name.split("/"))
            if np.hypot(*offset[:2]) < WELL_RADIUS and 0 <= offset[2] < WELL_DEPTH:
                return name
        return None

    def touching(self) -> set[str]:
        """What the arm runs into: the table or a plate. URSim knows of neither, and drives through both."""
        solid = {self.model.geom(name).id: name for name in ("table", *PLATES)}
        return {solid[g] for contact in self.data.contact for g in contact.geom if g in solid}

    def update(self, time: float, joints: np.ndarray, drawing: bool) -> None:
        """Moves the arm to `joints`, and the plunger as far as it gets by controller time `time`.

        ponytail: the volume is a constant-rate stand-in started by the arm's digital output 0; take it from labsim's
        syringe pump once that is on main.
        """
        self.data.qpos[:6] = joints
        mujoco.mj_forward(self.model, self.data)
        step = 0.0 if self.time is None else max(0.0, time - self.time) * RATE
        self.time = time
        held = min(VOLUME, self.held + step) if drawing else max(0.0, self.held - step)
        if held != self.held:
            well = self.well()
            if well is None:
                msg = f"the plunger moves with the tip in no well, at {self.tip.round(4)}"
                raise RuntimeError(msg)
            self.volumes[well] += self.held - held
            self.held = held
        self._draw("held", self.held, TIP_RADIUS, np.array([0, 0, 0.150]), -1)
        for name, volume in self.volumes.items():
            self._draw(name, volume, WELL_RADIUS, well_bottom(*name.split("/")), 1)

    def _draw(self, name: str, volume: float, radius: float, end: np.ndarray, up: int) -> None:
        """Draws `volume` as a cylinder that grows from `end`."""
        geom = self.model.geom(name)
        half = max(volume * 1e-9 / (np.pi * radius**2) / 2, 1e-6)
        geom.size[1] = half
        geom.pos[:] = end + np.array([0, 0, up * half])
        geom.rgba[3] = LIQUID[3] if volume > 0.01 else 0
