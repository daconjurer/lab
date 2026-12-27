#!/bin/sh
# Starts URSim in Docker, reachable from this machine only: `ursim.sh start [ur5e|ur3e]` or `ursim.sh stop`.
# Its own screen is at http://localhost:6080/vnc.html
set -eu
name=vs883-ursim
image=universalrobots/ursim_e-series:5.26.3
case "${1:-}" in
stop) docker rm -f "$name" ;;
start)
    case "${2:-ur5e}" in
    ur5e) model=UR5 ;;
    ur3e) model=UR3 ;;
    *) echo "unknown arm $2" >&2; exit 2 ;;
    esac
    # One arm at a time, since both would use the same ports.
    running=$(docker inspect -f '{{range .Config.Env}}{{println .}}{{end}}' "$name" 2>/dev/null | sed -n 's/^ROBOT_MODEL=//p')
    [ -z "$running" ] || [ "$running" = "$model" ] || docker rm -f "$name" >/dev/null
    [ -n "$(docker ps -q -f "name=^$name$")" ] || docker run -d --rm --name "$name" --platform linux/amd64 -e ROBOT_MODEL=$model \
        -p 127.0.0.1:29999:29999 -p 127.0.0.1:30002:30002 -p 127.0.0.1:30004:30004 -p 127.0.0.1:6080:6080 "$image"
    # The dashboard answers before the controller is up.
    for _ in $(seq 90); do
        case "$(printf 'robotmode\nquit\n' | nc -w 2 127.0.0.1 29999 2>/dev/null || true)" in
        *NO_CONTROLLER* | *DISCONNECTED* | *BOOTING* | "") sleep 1 ;;
        *Robotmode*) echo "URSim is ready"; exit 0 ;;
        *) sleep 1 ;;
        esac
    done
    echo "URSim did not start" >&2
    exit 1
    ;;
*) echo "usage: $0 start|stop" >&2; exit 2 ;;
esac
