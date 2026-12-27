"""The Flex's deck: gantry, pipettes, tip rack, two plates, trash, and the liquid the plunger moves.

The world frame is the deck's, in metres, with its origin at the front left slot. The four joints hold the position of
the nozzles in that frame. The robot itself is drawn as plain shapes.
"""

import json

import mujoco
import numpy as np

from scene import BOX, CYLINDER, HEIGHT, HERE, LIQUID, WIDTH

TIPS = json.loads((HERE / "assets/opentrons_flex_96_tiprack_1000ul.json").read_text())
PLATE = json.loads((HERE / "assets/corning_96_wellplate_360ul_flat.json").read_text())
SLOT = (0.164, 0.107)  # between two slots
PLACES = {"tips": (1, 2), "source": (0, 1), "target": (1, 1)}  # B2, C1 and C2

# From the Flex's defaults: where the right nozzle is with every motor at home, and the left one beside it.
HOME = np.array([477.2 + 40.5 - 8, 493.8 - 60.5 - 22, 253.475 + 255.675 - 259.15]) / 1000
LEFT = -0.054
BOTTOM = 71.5  # mm, where the 1000 µL pipette's plunger starts an aspiration
# Opentrons' calibration: up to each volume in µL, a slope and an offset that give the µL moved per mm of travel.
TABLE = json.loads((HERE / "assets/flex_1channel_1000_v3.4.json").read_text())["supportedTips"]["t1000"]["aspirate"]["default"]["1"]
VOLUMES = np.array([0.0, *(row[0] for row in TABLE)])
TRAVELS = np.array([0.0, *(volume / (slope * volume + offset) for volume, slope, offset in TABLE)])
FILLED = 300.0  # µL in each source well at the start
WELLS = ["A1", "B1", "C1"]
RADIUS, DEPTH = PLATE["wells"]["A1"]["diameter"] / 2000, PLATE["wells"]["A1"]["depth"] / 1000
BORE = 0.002  # the tip's radius inside, near its end


def spot(place: str, labware: dict, well: str) -> np.ndarray:
    """The bottom centre of a well, or of a tip in its rack."""
    at, slot = labware["wells"][well], PLACES[place]
    return np.array([slot[0] * SLOT[0], slot[1] * SLOT[1], 0]) + np.array([at["x"], at["y"], at["z"]]) / 1000


def describe() -> mujoco.MjSpec:
    spec = mujoco.MjSpec()
    world = spec.worldbody

    def geom(body, kind, pos, size, rgba, name="", solid=""):
        # What the robot must not run into is named `solid/...`, for `FlexScene.touching`.
        name = f"solid/{solid}" if solid else name
        body.add_geom(name=name, type=kind, pos=pos, size=size, rgba=rgba, contype=0, conaffinity=0)

    spec.add_texture(
        name="sky", type=mujoco.mjtTexture.mjTEXTURE_SKYBOX, builtin=mujoco.mjtBuiltin.mjBUILTIN_GRADIENT,
        rgb1=(0.75, 0.82, 0.9), rgb2=(0.35, 0.42, 0.5), width=256, height=1536,
    )
    world.add_light(pos=(-0.2, -0.8, 1.6), dir=(0.3, 0.7, -1), diffuse=(0.7, 0.7, 0.7), castshadow=True)
    spec.visual.headlight.ambient = (0.35, 0.35, 0.35)
    spec.visual.global_.offwidth, spec.visual.global_.offheight = WIDTH, HEIGHT
    spec.visual.map.znear = 0.005
    dark, grey, white = (0.16, 0.17, 0.19, 1), (0.55, 0.57, 0.6, 1), (0.93, 0.93, 0.95, 1)

    # The deck, its twelve slots, and the frame the gantry runs on.
    geom(world, mujoco.mjtGeom.mjGEOM_PLANE, (0, 0, -0.12), (4, 4, 0.1), (0.35, 0.38, 0.42, 1))
    geom(world, BOX, (0.23, 0.21, -0.012), (0.34, 0.30, 0.010), (0.62, 0.64, 0.67, 1), solid="deck")
    for column in range(3):
        for row in range(4):
            geom(world, BOX, (column * SLOT[0] + 0.064, row * SLOT[1] + 0.043, -0.001), (0.063, 0.042, 0.001), (0.74, 0.76, 0.79, 1))
    for x in (-0.095, 0.555):
        # The beam rides on top of the rails, 1 mm clear of them.
        geom(world, BOX, (x, 0.21, 0.459), (0.012, 0.32, 0.010), grey, solid=f"rail at {x}")
        for y in (-0.098, 0.518):
            geom(world, BOX, (x, y, 0.169), (0.012, 0.012, 0.280), grey, solid=f"post at {x}, {y}")

    for place in ("source", "target"):
        size = np.array([PLATE["dimensions"][f"{a}Dimension"] for a in "xyz"]) / 1000
        slot, floor = PLACES[place], PLATE["wells"]["A1"]["z"] / 1000
        geom(world, BOX, (slot[0] * SLOT[0] + size[0] / 2, slot[1] * SLOT[1] + size[1] / 2, floor / 2), (*size[:2] / 2, floor / 2), white, solid=place)
        for well in PLATE["wells"]:
            geom(world, CYLINDER, spot(place, PLATE, well) + (0, 0, DEPTH / 2), (RADIUS + 0.0006, DEPTH / 2, 0), (0.8, 0.88, 0.95, 0.25))
        for well in WELLS:
            geom(world, CYLINDER, spot(place, PLATE, well), (RADIUS, 1e-4, 0), LIQUID, f"{place}/{well}")

    size = np.array([TIPS["dimensions"][f"{a}Dimension"] for a in "xyz"]) / 1000
    corner = np.array([PLACES["tips"][0] * SLOT[0], PLACES["tips"][1] * SLOT[1]])
    geom(world, BOX, (*(corner + size[:2] / 2), 0.036), (*size[:2] / 2, 0.036), (0.25, 0.27, 0.3, 1), solid="rack")
    length = TIPS["parameters"]["tipLength"] / 1000
    for well in TIPS["wells"]:
        geom(world, CYLINDER, spot("tips", TIPS, well) + (0, 0, TIPS["wells"][well]["depth"] / 1000 - length / 2), (0.0030, length / 2, 0), (0.85, 0.9, 0.95, 1), f"tip/{well}")
    # The bin's place and size are those of `movableTrashA3` in Opentrons' deck definition; it is wider than its slot.
    x, y, w, d = 0.32175 + 0.1125, 0.325 + 0.039, 0.1125, 0.039
    for side, dx, dy, sx, sy in (("back", 0, d, w, 0.002), ("front", 0, -d, w, 0.002), ("right", w, 0, 0.002, d), ("left", -w, 0, 0.002, d)):
        geom(world, BOX, (x + dx, y + dy, 0.02), (sx, sy, 0.02), (0.75, 0.35, 0.15, 1), solid=f"trash, {side}")

    slide = mujoco.mjtJoint.mjJNT_SLIDE
    bridge = world.add_body(name="bridge")
    bridge.add_joint(name="y", type=slide, axis=(0, 1, 0))
    geom(bridge, BOX, (0.23, 0.085, 0.50), (0.325, 0.022, 0.030), white)
    carriage = bridge.add_body(name="carriage")
    carriage.add_joint(name="x", type=slide, axis=(1, 0, 0))
    geom(carriage, BOX, (LEFT / 2, 0.052, 0.47), (0.058, 0.010, 0.085), dark)
    for side, offset in (("right", 0.0), ("left", LEFT)):
        pipette = carriage.add_body(name=side, pos=(offset, 0, 0))
        pipette.add_joint(name=f"z_{side}", type=slide, axis=(0, 0, 1))
        geom(pipette, BOX, (0, 0.010, 0.185), (0.024, 0.030, 0.115), white)
        geom(pipette, BOX, (0, -0.0205, 0.20), (0.012, 0.001, 0.05), (0.2, 0.45, 0.7, 1))
        # The nose goes about 10 mm into a tip, so it is thinner than one until above its neighbours.
        geom(pipette, CYLINDER, (0, 0, 0.046), (0.009, 0.026, 0), grey)
        geom(pipette, CYLINDER, (0, 0, 0.010), (0.0027, 0.010, 0), dark)
        if side == "right":
            geom(pipette, CYLINDER, (0, 0, 0), (0.0030, 1e-4, 0), (0.85, 0.9, 0.95, 0.45), "tip")
            # Just wider than the tip, or MuJoCo may draw the tip over it; its height still follows from the bore.
            geom(pipette, CYLINDER, (0, 0, 0), (0.0032, 1e-4, 0), LIQUID, "held")
            pipette.add_camera(name="close", pos=(0.0, -0.20, 0.0), xyaxes=(1, 0, 0, 0, 0.371, 0.928), fovy=36)
    world.add_camera(name="bench", pos=(0.20, -0.86, 0.80), xyaxes=(1, 0, 0, 0, 0.53, 0.848), fovy=43)
    return spec


class FlexScene:
    """The deck at one moment: follows the motors, and keeps the volume in each well and in the tip."""

    def __init__(self) -> None:
        self.model = describe().compile()
        # MuJoCo skips the position of a geom that was compiled at its body's origin; `_draw` moves those later.
        self.model.geom_sameframe[:] = mujoco.mjtSameFrame.mjSAMEFRAME_NONE
        self.data = mujoco.MjData(self.model)
        names = {g: self.model.geom(g).name for g in range(self.model.ngeom)}
        self.solids = {g: name for g, name in names.items() if name.startswith(("solid/", "tip/"))}
        self.moving = {g: name for g, name in names.items() if self.model.geom_bodyid[g] and name != "held"}
        self.plunger: float | None = None
        self.length = 0.0
        self.reset()

    def reset(self) -> None:
        """Fills the source wells and the tip rack, and empties the rest."""
        self.held = 0.0
        self.volumes = {f"{p}/{w}": FILLED if p == "source" else 0.0 for p in ("source", "target") for w in WELLS}
        for well in TIPS["wells"]:
            self.model.geom(f"tip/{well}").rgba[3] = 1

    @property
    def nozzle(self) -> np.ndarray:
        return self.data.body("right").xpos

    @property
    def end(self) -> np.ndarray:
        """The end of the tip, or of the nozzle without one."""
        return self.nozzle - (0, 0, self.length)

    def well(self) -> str | None:
        """The well the tip is in, if any."""
        for name in self.volumes:
            offset = self.end - spot(name.split("/")[0], PLATE, name.split("/")[1])
            if self.length and np.hypot(*offset[:2]) < RADIUS and 0 <= offset[2] < DEPTH:
                return name
        return None

    def touching(self) -> set[str]:
        """What the robot runs into. A tip belongs in a hole of the rack and in a well, and the nose in its tip."""
        found = set()
        rack = {w: np.hypot(*(spot("tips", TIPS, w) - self.nozzle)[:2]) for w in TIPS["wells"]}
        hole = min(rack, key=rack.get) if min(rack.values()) < 0.001 else None
        for part, part_name in self.moving.items():
            if part_name == "tip" and not self.length:
                continue
            for solid, solid_name in self.solids.items():
                gone = self.model.geom_rgba[solid][3] == 0
                if gone or (hole and solid_name in ("solid/rack", f"tip/{hole}")):
                    continue
                near = self.model.geom_rbound[part] + self.model.geom_rbound[solid] + self.length
                if np.linalg.norm(self.data.geom_xpos[part] - self.data.geom_xpos[solid]) > near:
                    continue
                if mujoco.mj_geomDistance(self.model, self.data, part, solid, 0.001, None) < 0:
                    found.add(solid_name.removeprefix("solid/"))
        for place in ("source", "target"):
            if self.length and self.end[2] < PLATE["dimensions"]["zDimension"] / 1000:
                offsets = [(self.end - spot(place, PLATE, w))[:2] for w in PLATE["wells"]]
                nearest = min(np.hypot(*offset) for offset in offsets)
                if RADIUS - 0.0030 < nearest < 0.0075:
                    found.add(f"{place}, a well's wall")
        return found

    def update(self, axes: dict[str, float], tip: float) -> None:
        """Moves the gantry to the motors' positions in mm, and the liquid by where the plunger is."""
        data, home = self.data, HOME
        data.joint("x").qpos = home[0] - axes["X"] / 1000
        data.joint("y").qpos = home[1] - axes["Y"] / 1000
        data.joint("z_right").qpos = home[2] - axes["Z_R"] / 1000
        data.joint("z_left").qpos = home[2] - axes["Z_L"] / 1000
        mujoco.mj_forward(self.model, data)
        if tip and not self.length:
            taken = min(TIPS["wells"], key=lambda w: np.hypot(*(spot("tips", TIPS, w) - self.nozzle)[:2]))
            self.model.geom(f"tip/{taken}").rgba[3] = 0
        self.length = tip / 1000
        plunger = axes["P_R"]
        if self.plunger is not None and plunger != self.plunger and (well := self.well()):
            held = float(np.interp(BOTTOM - plunger, TRAVELS, VOLUMES))
            self.volumes[well] += self.held - held
            self.held = held
        self.plunger = plunger
        if not self.length:
            self.held = 0.0
        self._draw("tip", self.length, 0.0, -1, 0.45)
        self._draw("held", self.held * 1e-9 / (np.pi * BORE**2), -self.length, 1, LIQUID[3])
        for name, volume in self.volumes.items():
            place, well = name.split("/")
            geom, bottom = self.model.geom(name), spot(place, PLATE, well)
            geom.pos[:2] = bottom[:2]
            self._draw(name, max(volume, 0) * 1e-9 / (np.pi * RADIUS**2), bottom[2], 1, LIQUID[3])

    def _draw(self, name: str, height: float, base: float, up: int, alpha: float) -> None:
        """Draws a cylinder of `height` that grows from `base`."""
        geom = self.model.geom(name)
        geom.size[1] = max(height / 2, 1e-6)
        geom.pos[2] = base + up * height / 2
        geom.rgba[3] = alpha if height > 1e-6 else 0
