"""Drives a running labsim from Python, using only the standard library.

The commands and framing follow the reference device, the IKA RCT digital hotplate stirrer: NAMUR commands such as
`IN_PV_1` (read the external temperature), ended by a blank, CR and LF.
Its public manual, "IKA Plate (RCT digital) / RCT 5 digital" (document 20000023651g_EN, 04/2024, pp. 29-31), is at
https://www.wolflabs.co.uk/documents/IKA_Stirrers-magnetic_RCT-digital-manual.pdf
The sample config runs a simulated RCT digital as `rct-1`.

Start the simulator with the sample config first:

    cargo run -p labsim -- --config crates/labsim/examples/labsim.toml

then run `python3 crates/labsim/examples/try.py`.
"""

import socket

CONTROL = ("127.0.0.1", 4100)
DEVICE = ("127.0.0.1", 5001)


def read_line(sock: socket.socket) -> bytes:
    """Reads one line, up to and including LF."""
    line = b""
    while not line.endswith(b"\n"):
        byte = sock.recv(1)
        if not byte:
            msg = "connection closed"
            raise ConnectionError(msg)
        line += byte
    return line


def control(sock: socket.socket, command: str) -> list[str]:
    """Sends a control command; returns the reply line and any lines it announces (`ok <n>`)."""
    sock.sendall(f"{command}\n".encode())
    reply = read_line(sock).decode().strip()
    match reply.split():
        case ["ok", count]:
            return [reply, *(read_line(sock).decode().strip() for _ in range(int(count)))]
        case _:
            return [reply]


def main() -> None:
    """Sends a device command, injects a fault, and reads the action log and the device's state back."""
    device = socket.create_connection(DEVICE, timeout=1)
    ctl = socket.create_connection(CONTROL, timeout=1)

    # Device commands end with a blank, CR and LF, as on the RCT digital; replies end the same way.
    device.sendall(b"IN_PV_1 \r\n")
    print("reply:", read_line(device))

    # Inject a fault: the next command gets no reply, as when the device is switched off.
    print("fault:", control(ctl, "fault rct-1 no_reply once"))
    device.sendall(b"IN_PV_2 \r\n")
    try:
        print("reply:", read_line(device))
    except TimeoutError:
        print("reply: none within 1 s, as injected")

    # The action log has every command the device received, faulted ones included.
    print("actions:", control(ctl, "actions rct-1")[1:])

    # What the device shows that NAMUR cannot read: heating, stirring and Er02.
    print("state:", control(ctl, "state rct-1")[1:])


if __name__ == "__main__":
    main()
