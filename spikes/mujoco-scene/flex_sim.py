"""Runs inside the Flex's container: Opentrons' robot server, with a simulator that takes the time a real move does.

Their simulator jumps to each target. Here a move goes through the motion planner the real robot uses, with its limits
on speed and acceleration, and the motors' positions are sent to whoever connects to port 31951, one JSON line each.
Homing is the exception: the real robot looks for its switches, and here it is a plain move, the pipettes first.
"""

import asyncio
import json
import socketserver
import threading
import time

from opentrons.hardware_control.backends.ot3simulator import OT3Simulator
from opentrons.hardware_control.backends.ot3utils import (
    get_system_constraints,
    get_system_constraints_for_plunger_acceleration,
)
from opentrons.hardware_control.instruments.ot3.pipette import Pipette
from opentrons.hardware_control.types import Axis
from opentrons_hardware.hardware_control.motion_planning import MoveManager
from opentrons_hardware.hardware_control.motion_planning.types import ZeroLengthMoveError
from robot_server.app import app  # noqa: F401, what uvicorn serves

STEP = 0.005  # seconds between two positions
HOMING_SPEED = 200  # mm/s
PLUNGERS = [Axis.P_L, Axis.P_R]
STATE = {"time": 0.0, "tip": 0.0, "axes": {}}


async def move(self, origin, target, speed=None, stop_condition=None, nodes_in_moves_only=True, delay=None):
    """Moves as `OT3Controller.move` plans it, one step at a time. `delay`, for liquid tracking, is ignored."""
    for axis in origin:
        self._engaged_axes[axis] = True
    planner = MoveManager(constraints=self.__dict__.get("_limits") or limits(self))
    try:
        goal = planner.devectorize_axes(origin, target, speed or HOMING_SPEED, PLUNGERS)
        _, plans = planner.plan_motion(origin=origin, target_list=[goal])
    except ZeroLengthMoveError:
        return
    at, begun, planned = {axis: float(origin[axis]) for axis in target}, time.monotonic(), 0.0
    for part in plans[-1]:
        for block in part.blocks:
            length, v0, a = float(block.time), float(block.initial_speed), float(block.acceleration)
            while (t := time.monotonic() - begun - planned) < length:
                put(self, {axis: at[axis] + float(u) * (v0 * t + a * t * t / 2) for axis, u in part.unit_vector.items()})
                await asyncio.sleep(STEP)
            for axis, u in part.unit_vector.items():
                at[axis] += float(u) * float(block.distance)
            planned += length
    put(self, target)


async def home(self, axes, gantry_load):
    axes = list(axes or self._position)
    pipettes = [axis for axis in axes if axis in (Axis.Z_L, Axis.Z_R, Axis.Z_G)]
    for group in (pipettes, [axis for axis in axes if axis not in pipettes and axis != Axis.G]):
        if group:
            await move(self, {axis: self._position.get(axis, 0.0) for axis in group}, dict.fromkeys(group, 0.0))
    return await jump_home(self, axes, gantry_load)


def put(self, positions):
    self._position.update(positions)
    self._encoder_position.update(positions)
    STATE["axes"] = {axis.name: float(at) for axis, at in self._position.items()}


def limits(self):
    return get_system_constraints(self._configuration.motion_settings, self._sim_gantry_load)


def limit_gantry(self, gantry_load):
    self._sim_gantry_load = gantry_load
    self._limits = limits(self)


def limit_plunger(self, mount, acceleration, gantry_load, high_speed_pipette=False):
    self._sim_gantry_load = gantry_load
    self._limits = get_system_constraints_for_plunger_acceleration(
        self._configuration.motion_settings, gantry_load, mount, acceleration, high_speed_pipette
    )


def add_tip(self, tip_length):
    their_add_tip(self, tip_length)
    STATE["tip"] = float(tip_length)


def remove_tip(self):
    their_remove_tip(self)
    STATE["tip"] = 0.0


jump_home, their_add_tip, their_remove_tip = OT3Simulator.home, Pipette.add_tip, Pipette.remove_tip
OT3Simulator.move, OT3Simulator.home = move, home
OT3Simulator.update_constraints_for_gantry_load = limit_gantry
OT3Simulator.update_constraints_for_plunger_acceleration = limit_plunger
Pipette.add_tip, Pipette.remove_tip = add_tip, remove_tip


class Positions(socketserver.StreamRequestHandler):
    def handle(self):
        try:
            while True:
                self.wfile.write(json.dumps(STATE | {"time": time.monotonic()}).encode() + b"\n")
                time.sleep(0.01)
        except OSError:
            pass  # the reader left


class Server(socketserver.ThreadingTCPServer):
    allow_reuse_address = daemon_threads = True


threading.Thread(target=Server(("", 31951), Positions).serve_forever, daemon=True).start()
