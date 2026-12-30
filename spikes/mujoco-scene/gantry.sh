#!/bin/sh
# Starts the grblHAL simulator with four axes and limit switches: `gantry.sh start` or `gantry.sh stop`.
# It speaks G-code on TCP port 2323, reachable from this machine only, to one client at a time.
set -eu
cd "$(dirname "$0")"
name=vs931-gantry
commit=e95f5c0982898d501623046c4dbae8152d2c744a
case "${1:-}" in
stop) docker rm -f "$name" ;;
start)
    # Debian trixie: grblHAL needs glibc 2.38 or later.
    docker build -q -t "$name" -f - . <<DOCKERFILE
FROM debian:trixie-slim AS build
RUN apt-get update -qq && apt-get install -y -qq git cmake gcc make ca-certificates >/dev/null
RUN git clone -q https://github.com/grblHAL/Simulator /src && git -C /src checkout -q $commit \
    && git -C /src submodule update -q --init --recursive
COPY grbl_machine.patch /
RUN git -C /src apply /grbl_machine.patch && cmake -S /src -B /build -DCMAKE_C_FLAGS=-DN_AXIS=4 >/dev/null \
    && make -s -C /build -j4 grblHAL_sim
FROM debian:trixie-slim
COPY --from=build /build/grblHAL_sim /usr/local/bin/
WORKDIR /data
CMD ["grblHAL_sim", "-n", "-p", "2323"]
DOCKERFILE
    docker rm -f "$name" >/dev/null 2>&1 || true
    docker run -d --rm --init --name "$name" -p 127.0.0.1:2323:2323 "$name" >/dev/null
    echo "the gantry's controller is ready"
    ;;
*) echo "usage: $0 start|stop" >&2; exit 2 ;;
esac
