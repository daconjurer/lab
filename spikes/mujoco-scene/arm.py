"""The arms, built from Universal Robots' own dimensions and meshes, so their lengths are the ones URSim uses."""

import sys
from dataclasses import dataclass
from pathlib import Path

import mujoco
import numpy as np
import trimesh
import yaml

DESCRIPTION = Path(__file__).parent / "ur_description"
LINKS = ["base", "shoulder", "upper_arm", "forearm", "wrist_1", "wrist_2", "wrist_3"]


@dataclass(frozen=True)
class Arm:
    """An arm, and where it finds the plates: the corner nearest the origin of the labware's definition."""

    name: str
    home: tuple[float, ...]
    plates: dict[str, tuple[float, float]]


# At zero the arm points along -x, so about a quarter turn faces it to the plates, at -y; its elbow stays up.
ARMS = {
    "ur5e": Arm("ur5e", (1.24, -1.5, 1.7, -1.77, -1.571, 0.0), {"plate_1": (-0.30, -0.45), "plate_2": (0.10, -0.45)}),
    "ur3e": Arm("ur3e", (1.24, -1.5, 1.7, -1.77, -1.571, 0.0), {"plate_1": (-0.22, -0.35), "plate_2": (0.07, -0.35)}),
}


def chosen() -> Arm:
    """The arm named on the command line, the UR5e if none is."""
    name = sys.argv[1] if len(sys.argv) > 1 else "ur5e"
    if name not in ARMS:
        sys.exit(f"unknown arm {name}, expected one of: {', '.join(ARMS)}")
    return ARMS[name]


def _read(path: Path) -> dict:
    class Loader(yaml.SafeLoader):
        pass

    Loader.add_constructor("!degrees", lambda loader, node: np.radians(float(loader.construct_scalar(node))))
    return yaml.load(path.read_text(), Loader)  # noqa: S506, a SafeLoader


def _pose(at: dict) -> dict:
    """A URDF origin as MuJoCo's position and quaternion."""
    quat = np.zeros(4)
    mujoco.mju_euler2Quat(quat, np.array([at["roll"], at["pitch"], at["yaw"]], dtype=float), "XYZ")
    return {"pos": [at["x"], at["y"], at["z"]], "quat": quat}


def add_arm(spec: mujoco.MjSpec, arm: Arm) -> mujoco.MjsBody:
    """Adds the arm at the origin, in the frame URSim calls its base, and returns its last link: z out of the flange."""
    joints = _read(DESCRIPTION / f"config/{arm.name}/default_kinematics.yaml")["kinematics"]
    looks = _read(DESCRIPTION / f"config/{arm.name}/visual_parameters.yaml")["mesh_files"]
    body = spec.worldbody
    for link in LINKS:
        if link == "base":
            body = body.add_body(name="base")
        else:
            body = body.add_body(name=link, **_pose(joints[link]))
            body.add_joint(name=link, axis=(0, 0, 1))
        look, offset = looks[link], _pose(looks[link]["mesh_offset"])
        # MuJoCo reads no COLLADA, so each part of the drawing goes in as vertices, faces and a colour.
        drawing = trimesh.load_scene(DESCRIPTION / look["visual"]["mesh"]["path"])
        for number, part in enumerate(drawing.dump()):
            name = f"{link}_{number}"
            spec.add_mesh(name=name, uservert=part.vertices.ravel(), userface=part.faces.ravel())
            colour = np.array(part.visual.material.main_color) / 255
            body.add_geom(type=mujoco.mjtGeom.mjGEOM_MESH, meshname=name, rgba=colour, contype=0, conaffinity=0, **offset)
        spec.add_mesh(name=f"{link}_solid", file=str(DESCRIPTION / look["collision"]["mesh"]["path"]))
        # Group 3 is not drawn; for contacts MuJoCo takes the mesh's convex hull.
        body.add_geom(type=mujoco.mjtGeom.mjGEOM_MESH, meshname=f"{link}_solid", group=3, **offset)
    return body
