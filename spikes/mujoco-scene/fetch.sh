#!/bin/sh
# Fetches the UR5e model from MuJoCo Menagerie at a pinned commit; its folder is 31 MB, so it is not kept here.
set -eu
cd "$(dirname "$0")"
commit=0b8773ab17a2472e819ac366cd9f73d4df352435
[ "$(git -C menagerie rev-parse HEAD 2>/dev/null)" = "$commit" ] && [ -f menagerie/universal_robots_ur5e/ur5e.xml ] && exit
mkdir -p menagerie
git -C menagerie init -q
git -C menagerie sparse-checkout set universal_robots_ur5e
git -C menagerie fetch -q --depth 1 --filter=blob:none https://github.com/google-deepmind/mujoco_menagerie "$commit"
git -C menagerie remote add origin https://github.com/google-deepmind/mujoco_menagerie 2>/dev/null || true
git -C menagerie config remote.origin.promisor true
git -C menagerie checkout -q "$commit"
