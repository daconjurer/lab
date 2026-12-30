"""A plain gantry with a tool that can be swapped, glassware on its deck, and the liquid a syringe pump moves.

The world frame is the deck's: its origin is the front left end of the tool's reach, in metres. Volumes are in µL.
The machine and the vessels are drawn by us, with typical dimensions and not those of a product.
"""

from dataclasses import dataclass

import mujoco
import numpy as np
import trimesh

from scene import BOX, CYLINDER, HEIGHT, LIQUID, WIDTH

REACH = np.array([0.500, 0.300, 0.200])
PULLOFF = 0.001  # how far homing backs off from the limit switches, which are at the positive ends
MOUNT = REACH + PULLOFF + (0, 0, 0.110)  # where the tool is mounted when every axis is at its switch
STROKE, SYRINGE = 60.0, 10_000.0  # the pump's stroke in mm, and what it holds in µL
PER_MM = SYRINGE / STROKE
SLICES = 60  # discs that make up the liquid in a vessel
GLASS, STEEL = (0.75, 0.88, 0.95, 0.28), (0.78, 0.8, 0.83, 1)
DARK, GREY, WHITE = (0.16, 0.17, 0.19, 1), (0.55, 0.57, 0.6, 1), (0.93, 0.93, 0.95, 1)


@dataclass(frozen=True)
class Tool:
    """What the gantry carries: cylinders as (radius, from, to, colour), measured upwards from the tool's end."""

    parts: tuple[tuple[float, float, float, tuple], ...]

    @property
    def length(self) -> float:
        return max(part[2] for part in self.parts)


NEEDLE = Tool(((0.00075, 0, 0.080, STEEL), (0.004, 0.080, 0.095, (0.2, 0.45, 0.7, 1)), (0.010, 0.095, 0.110, DARK)))


class Vessel:
    """A round vessel, as the radius of its wall inside and outside at each height above its base."""

    def __init__(self, at: tuple[float, float], base: float, floor: float, inside: np.ndarray, wall: float, outside: np.ndarray | None = None):
        self.at, self.base, self.top = np.array(at), base, float(inside[-1, 0])
        self.z = np.linspace(0, self.top, 1000)
        self.floor = float(self.z[np.searchsorted(self.z, floor)])
        self.inner = np.where(self.z < self.floor, 0, np.interp(self.z, *inside.T))
        self.outer = np.interp(self.z, *(inside + (0, wall) if outside is None else outside).T)
        areas = np.pi * self.inner**2
        self.volume = np.concatenate([[0], np.cumsum(areas[1:] * (areas[:-1] > 0) * np.diff(self.z))]) * 1e9

    def level(self, volume: float) -> float:
        """How high above the vessel's base the liquid stands."""
        start = np.searchsorted(self.z, self.floor)
        return float(np.interp(volume, self.volume[start:], self.z[start:]))

    def hit(self, end: np.ndarray, radius: float, low: float, high: float) -> bool:
        """Whether an upright cylinder, from `low` to `high` above the tool's end, cuts the wall or the floor."""
        away, heights = np.hypot(*(end[:2] - self.at)), self.z + self.base - end[2]
        at = (heights >= low) & (heights <= high)
        return bool(np.any(at & (away + radius > self.inner) & (away - radius < self.outer)))

    def mesh(self) -> trimesh.Trimesh:
        keep = slice(None, None, 20)
        start = np.searchsorted(self.z, self.floor)
        outer = np.column_stack([self.outer, self.z])[keep]
        inner = np.column_stack([self.inner, self.z])[start:][keep]
        line = np.vstack([[0, 0], outer, [self.outer[-1], self.top], [self.inner[-1], self.top], inner[::-1], [0, self.z[start]]])
        return trimesh.creation.revolve(line, sections=48)


def straight(at: tuple[float, float], radius: float, height: float, wall: float = 0.0015, base: float = 0.0) -> Vessel:
    return Vessel(at, base, 0.002, np.array([[0, radius], [height, radius]]), wall)


def vial(at: tuple[float, float]) -> Vessel:
    """20 mL, with a shoulder and a neck."""
    return Vessel(at, 0, 0.002, np.array([[0, 0.0126], [0.042, 0.0126], [0.047, 0.0085], [0.058, 0.0085]]), 0.0012)


def round_flask(at: tuple[float, float], base: float) -> Vessel:
    """100 mL, a sphere with a straight neck."""
    outside, inside, neck, height = 0.032, 0.0305, 0.008, 0.105
    z = np.linspace(0, height, 400)

    def profile(radius: float, neck: float) -> np.ndarray:
        ball = np.sqrt(np.maximum(radius**2 - (z - outside) ** 2, 0))
        return np.column_stack([z, np.where(z > outside, np.maximum(ball, neck), ball)])

    return Vessel(at, base, outside - inside, profile(inside, neck), 0, profile(outside, neck + 0.0015))


RING = 0.018  # the cork ring's height; the flask's sphere rests on its inner edge, 20 mm from the middle
VESSELS = {
    "beaker": straight((0.100, 0.150), 0.024, 0.070),
    "vial": vial((0.250, 0.150)),
    "flask": round_flask((0.400, 0.150), RING + np.sqrt(0.032**2 - 0.020**2) - 0.032),
}
BOTTLE = straight((0.745, 0.075), 0.033, 0.110)
STOCK = 200_000.0  # µL in the bottle at the start
PUMP = (0.655, 0.040)  # the syringe's axis; the pump's housing is behind it
OUTLET = 0.175  # the top of the syringe, under the valve
ROD = 0.066  # from the piston to the arm that moves it
TUBE = 24  # pieces that make up each tube


def describe(tool: Tool) -> mujoco.MjSpec:
    spec = mujoco.MjSpec()
    world = spec.worldbody

    def geom(body, kind, pos, size, rgba, name="", **more):
        body.add_geom(name=name, type=kind, pos=pos, size=size, rgba=rgba, contype=0, conaffinity=0, **more)

    def vessel(name: str, shape: Vessel) -> None:
        mesh = shape.mesh()
        spec.add_mesh(name=name, uservert=mesh.vertices.ravel(), userface=mesh.faces.ravel(), inertia=mujoco.mjtMeshInertia.mjMESH_INERTIA_SHELL)
        geom(world, mujoco.mjtGeom.mjGEOM_MESH, (*shape.at, shape.base), (0, 0, 0), GLASS, name, meshname=name)
        for index in range(SLICES):
            geom(world, CYLINDER, (*shape.at, shape.base), (0.001, 1e-4, 0), LIQUID, f"{name}/{index}")

    spec.add_texture(
        name="sky", type=mujoco.mjtTexture.mjTEXTURE_SKYBOX, builtin=mujoco.mjtBuiltin.mjBUILTIN_GRADIENT,
        rgb1=(0.75, 0.82, 0.9), rgb2=(0.35, 0.42, 0.5), width=256, height=1536,
    )
    world.add_light(pos=(-0.2, -0.8, 1.6), dir=(0.3, 0.7, -1), diffuse=(0.7, 0.7, 0.7), castshadow=True)
    spec.visual.headlight.ambient = (0.35, 0.35, 0.35)
    spec.visual.global_.offwidth, spec.visual.global_.offheight = WIDTH, HEIGHT
    spec.visual.map.znear = 0.005

    # The robot must not run into what is named `solid/...`.
    geom(world, mujoco.mjtGeom.mjGEOM_PLANE, (0, 0, -0.12), (4, 4, 0.1), (0.35, 0.38, 0.42, 1))
    geom(world, BOX, (0.34, 0.16, -0.010), (0.45, 0.26, 0.010), (0.62, 0.64, 0.67, 1), "solid/deck")
    for x in (-0.06, 0.56):
        geom(world, BOX, (x, 0.18, 0.259), (0.012, 0.23, 0.010), GREY, f"solid/rail at {x}")
        for y in (-0.038, 0.398):
            geom(world, BOX, (x, y, 0.1245), (0.012, 0.012, 0.1245), GREY, f"solid/post at {x}, {y}")
    ring = trimesh.creation.revolve([[0.020, 0], [0.036, 0], [0.036, RING], [0.020, RING], [0.020, 0]], sections=48)
    spec.add_mesh(name="ring", uservert=ring.vertices.ravel(), userface=ring.faces.ravel())
    geom(world, mujoco.mjtGeom.mjGEOM_MESH, (*VESSELS["flask"].at, 0), (0, 0, 0), (0.72, 0.53, 0.35, 1), "solid/ring", meshname="ring")
    for name, shape in {**VESSELS, "bottle": BOTTLE}.items():
        vessel(name, shape)

    # The pump: a syringe under its valve, on the front of a housing. An arm pulls the piston down to draw.
    bore, (x, y) = np.sqrt(PER_MM / np.pi) / 1000, PUMP
    geom(world, BOX, (x, y + 0.044, 0.105), (0.030, 0.030, 0.105), WHITE)
    geom(world, BOX, (x, y + 0.0135, 0.070), (0.005, 0.001, 0.045), DARK)
    geom(world, BOX, (x, y + 0.002, OUTLET + 0.013), (0.016, 0.012, 0.012), DARK)
    geom(world, CYLINDER, (x, y, OUTLET - 0.0325), (bore + 0.001, 0.0335, 0), (*GLASS[:3], 0.2))
    geom(world, CYLINDER, (x, y, OUTLET), (bore, 1e-4, 0), LIQUID, "syringe")
    geom(world, CYLINDER, (x, y, OUTLET), (bore, 0.002, 0), (0.05, 0.05, 0.05, 1), "piston")
    geom(world, CYLINDER, (x, y, OUTLET), (0.0025, 0.002, 0), STEEL, "rod")
    geom(world, BOX, (x, y + 0.005, OUTLET), (0.012, 0.012, 0.004), GREY, "arm")
    for name in ("inlet", "outlet"):
        for index in range(TUBE):
            geom(world, mujoco.mjtGeom.mjGEOM_CAPSULE, (0, 0, 0), (0.0012, 0.001, 0), (0.85, 0.92, 0.97, 1), f"{name}/{index}")

    slide = mujoco.mjtJoint.mjJNT_SLIDE
    bridge = world.add_body(name="bridge")
    bridge.add_joint(name="y", type=slide, axis=(0, 1, 0))
    geom(bridge, BOX, (0.25, 0.057, 0.300), (0.325, 0.020, 0.030), WHITE)
    carriage = bridge.add_body(name="carriage")
    carriage.add_joint(name="x", type=slide, axis=(1, 0, 0))
    geom(carriage, BOX, (0, 0.026, 0.300), (0.032, 0.010, 0.045), DARK)
    mount = carriage.add_body(name="mount")  # its origin is the end of the tool
    mount.add_joint(name="z", type=slide, axis=(0, 0, 1))
    geom(mount, BOX, (0, 0, tool.length + 0.150), (0.015, 0.015, 0.150), WHITE, "column")
    for index, (radius, low, high, colour) in enumerate(tool.parts):
        geom(mount, CYLINDER, (0, 0, (low + high) / 2), (radius, (high - low) / 2, 0), colour, f"tool/{index}")
    geom(world, CYLINDER, (0, 0, 0), (0.0006, 1e-4, 0), LIQUID, "stream")
    mount.add_camera(name="close", pos=(0.0, -0.20, 0.09), xyaxes=(1, 0, 0, 0, 0.5, 0.866), fovy=42)
    world.add_camera(name="bench", pos=(0.26, -0.80, 0.52), xyaxes=(1, 0, 0, 0, 0.40, 0.917), fovy=37)
    return spec


class GantryScene:
    """The machine at one moment, and the volume in the bottle, the syringe and each vessel."""

    def __init__(self, tool: Tool = NEEDLE) -> None:
        self.tool = tool
        self.model = describe(tool).compile()
        self.model.geom_sameframe[:] = mujoco.mjtSameFrame.mjSAMEFRAME_NONE  # `_draw` moves geoms afterwards
        self.data = mujoco.MjData(self.model)
        names = {g: self.model.geom(g).name for g in range(self.model.ngeom)}
        self.solids = {g: name.removeprefix("solid/") for g, name in names.items() if name.startswith("solid/")}
        self.moving = [g for g in names if self.model.geom_bodyid[g]]
        # From the bottle's floor, over its rim, to the valve.
        (x, y), (u, v) = PUMP, BOTTLE.at
        self._bend("inlet", (u, v, 0.006), (u - 0.005, v, 0.330), (x + 0.016, y, OUTLET + 0.013))
        self.reset()

    def reset(self) -> None:
        """Empties the vessels and fills the bottle. What the syringe holds stays."""
        self.held: float | None = getattr(self, "held", None)
        self.volumes = {"bottle": STOCK - (self.held or 0), "spilt": 0.0, **dict.fromkeys(VESSELS, 0.0)}

    @property
    def end(self) -> np.ndarray:
        """The end of the tool."""
        return self.data.body("mount").xpos

    def over(self) -> str | None:
        """The vessel the tool's end is in, if any."""
        for name, shape in VESSELS.items():
            z = self.end[2] - shape.base
            if shape.floor < z < shape.top and np.hypot(*(self.end[:2] - shape.at)) < np.interp(z, shape.z, shape.inner):
                return name
        return None

    def surface(self, name: str) -> float:
        """The height of the liquid in a vessel."""
        shape = {**VESSELS, "bottle": BOTTLE}[name]
        return shape.base + shape.level(self.volumes[name])

    def touching(self) -> set[str]:
        """What the robot runs into, and `<vessel>'s liquid` when the tool dips into it."""
        found = set()
        for part in self.moving:
            for solid, name in self.solids.items():
                if mujoco.mj_geomDistance(self.model, self.data, part, solid, 0.001, None) < 0:
                    found.add(name)
        # The column is square, so a cylinder around it stands in for it. The bridge is above every vessel.
        parts = [part[:3] for part in self.tool.parts] + [(0.0213, self.tool.length, self.tool.length + 0.3)]
        for name, shape in VESSELS.items():
            if any(shape.hit(self.end, *part) for part in parts):
                found.add(name)
        if (inside := self.over()) and self.volumes[inside] and self.end[2] < self.surface(inside):
            found.add(f"{inside}'s liquid")
        return found

    def update(self, machine: np.ndarray) -> None:
        """Moves the machine to where it is: X, Y, Z and the pump's piston, in mm from their limit switches.

        The pump has check valves, like a dispenser on a bottle: the piston draws from the bottle, and pushes out
        through the needle.
        """
        x, y, z = MOUNT + machine[:3] / 1000
        self.data.joint("x").qpos, self.data.joint("y").qpos, self.data.joint("z").qpos = x, y, z - self.tool.length
        mujoco.mj_forward(self.model, self.data)
        held = max(-machine[3] - PULLOFF * 1000, 0) * PER_MM
        if self.held is None:
            self.held = held
            self.volumes["bottle"] -= held
        pushed = self.held - held
        target = self.over()
        if pushed > 0:
            self.volumes[target or "spilt"] += pushed
        else:
            self.volumes["bottle"] += pushed
        self.held = held

        for name, shape in {**VESSELS, "bottle": BOTTLE}.items():
            level = self.surface(name) - shape.base
            edges = np.linspace(shape.floor, shape.top, SLICES + 1)
            for index, (low, high) in enumerate(zip(edges[:-1], np.minimum(edges[1:], level), strict=True)):
                radius = np.interp((low + max(high, low)) / 2, shape.z, shape.inner) - 0.0002
                self._draw(f"{name}/{index}", (*shape.at, shape.base + low), high - low, radius)
        mm = held / PER_MM / 1000
        self._draw("syringe", (*PUMP, OUTLET - mm), mm)
        self._draw("piston", (*PUMP, OUTLET - mm - 0.004), 0.004)
        self._draw("rod", (*PUMP, OUTLET - mm - 0.004 - ROD), ROD)
        self.model.geom("arm").pos[2] = OUTLET - mm - 0.004 - ROD
        # The other tube goes in at the top of the column, and down inside it to the tool.
        top = self.end + (0, 0, self.tool.length + 0.300)
        start = np.array([PUMP[0] - 0.016, PUMP[1], OUTLET + 0.013])
        self._bend("outlet", start, (start[0] - 0.04, start[1], 0.85), top)
        falls = pushed > 0 and target
        self._draw("stream", (*self.end[:2], self.surface(target) if falls else 0), self.end[2] - self.surface(target) if falls else 0)
        mujoco.mj_kinematics(self.model, self.data)

    def _draw(self, name: str, base: tuple, height: float, radius: float | None = None) -> None:
        """Draws a cylinder of `height` that stands on `base`."""
        geom = self.model.geom(name)
        geom.size[1] = max(height / 2, 1e-6)
        if radius is not None:
            geom.size[0] = radius
        geom.pos[:] = (*base[:2], base[2] + height / 2)
        geom.rgba[3] = 1 if height > 1e-6 else 0

    def _bend(self, name: str, start: tuple, pull: tuple, end: tuple) -> None:
        """Draws a tube from `start` to `end`, bent towards `pull`."""
        t = np.linspace(0, 1, TUBE + 1)[:, None]
        points = (1 - t) ** 2 * start + 2 * t * (1 - t) * np.array(pull) + t**2 * end
        for index, (a, b) in enumerate(zip(points[:-1], points[1:], strict=True)):
            geom = self.model.geom(f"{name}/{index}")
            geom.pos[:], geom.size[1] = (a + b) / 2, np.linalg.norm(b - a) / 2
            mujoco.mju_quatZ2Vec(geom.quat, (b - a) / np.linalg.norm(b - a))
