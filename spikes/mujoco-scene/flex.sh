#!/bin/sh
# Starts Opentrons' own robot server for a simulated Flex, moving in real time: `flex.sh start` or `flex.sh stop`.
# HTTP on 31950, and the motors' positions on 31951, both reachable from this machine only.
set -eu
cd "$(dirname "$0")"
name=vs885-flex
commit=e17f5911ac74bba9a6aedfaa7dbc74b13fc1001f
image="$name:$commit"
case "${1:-}" in
stop) docker rm -f "$name" ;;
start)
    if ! docker image inspect "$image" >/dev/null 2>&1; then
        mkdir -p opentrons
        git -C opentrons init -q
        git -C opentrons remote add origin https://github.com/Opentrons/opentrons 2>/dev/null || true
        git -C opentrons config remote.origin.promisor true
        git -C opentrons config remote.origin.partialclonefilter blob:none
        git -C opentrons sparse-checkout set api hardware hardware-testing performance-metrics robot-server scripts server-utils shared-data
        git -C opentrons fetch -q --depth 1 --filter=blob:none origin "$commit"
        git -C opentrons checkout -q "$commit"
        docker build -q -t "$image" -f - opentrons <<'DOCKERFILE'
FROM ghcr.io/astral-sh/uv:python3.12-bookworm
RUN apt-get update -qq && apt-get install -y -qq pkg-config libsystemd-dev gcc git >/dev/null
COPY . /ot
WORKDIR /ot/robot-server
RUN uv sync --frozen --no-dev
DOCKERFILE
    fi
    docker rm -f "$name" >/dev/null 2>&1 || true
    docker run -d --rm --name "$name" -p 127.0.0.1:31950:31950 -p 127.0.0.1:31951:31951 \
        -v "$PWD/flex_sim.py:/sim/flex_sim.py:ro" -e PYTHONPATH=/sim -e OT_ROBOT_SERVER_DOT_ENV_PATH=dev-flex.env \
        "$image" uv run --frozen --no-dev uvicorn flex_sim:app --host 0.0.0.0 --port 31950 --ws wsproto --lifespan on
    for _ in $(seq 60); do
        curl -sf -m 2 -H 'opentrons-version: *' http://127.0.0.1:31950/health >/dev/null && echo "the Flex is ready" && exit
        sleep 1
    done
    echo "the Flex did not start" >&2
    exit 1
    ;;
*) echo "usage: $0 start|stop" >&2; exit 2 ;;
esac
