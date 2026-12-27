#!/bin/sh
# Fetches Universal Robots' own dimensions and meshes of both arms at a pinned commit; they are not kept here.
set -eu
cd "$(dirname "$0")"
commit=d2d53bb3dd80ff343852c01464474fd2aee18453
[ "$(git -C ur_description rev-parse HEAD 2>/dev/null)" = "$commit" ] && exit
mkdir -p ur_description
cd ur_description
git init -q
git remote add origin https://github.com/UniversalRobots/Universal_Robots_ROS2_Description 2>/dev/null || true
git config remote.origin.promisor true
git config remote.origin.partialclonefilter blob:none
git sparse-checkout set config/ur3e config/ur5e meshes/ur3e meshes/ur5e
git fetch -q --depth 1 --filter=blob:none origin "$commit"
git checkout -q "$commit"
