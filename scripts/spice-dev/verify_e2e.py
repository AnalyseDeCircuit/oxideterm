"""Verify a live SPICE endpoint through the OxideTerm helper bridge.

Usage: verify_e2e.py <port> [output-prefix]

Connects with the neutral worker protocol (the exact contract the app uses),
captures the first non-empty frame, types a few keys, then waits for the
framebuffer to change. Both frames are written as PNG so they can be diffed
against the server's own screendump.
"""

import json
import subprocess
import sys
import time
from pathlib import Path

from PIL import Image

BRIDGE = Path(__file__).resolve().parents[2] / "target" / "debug" / "oxideterm-spice-helper.exe"


def read_exact(stream, size):
    buf = b""
    while len(buf) < size:
        chunk = stream.read(size - len(buf))
        if not chunk:
            raise EOFError
        buf += chunk
    return buf


def send(process, message):
    process.stdin.write((json.dumps(message) + "\n").encode())
    process.stdin.flush()


def read_frame(process, timeout, reject=None):
    """Reads events until a non-empty frame arrives, or the timeout expires.

    `reject` is a payload to skip: the bridge can still hold a copy of the
    frame that was already delivered, which would hide the effect of the keys.
    """
    deadline = time.time() + timeout
    while time.time() < deadline:
        line = process.stdout.readline()
        if not line:
            return None
        header = json.loads(line)
        kind = header.get("type")
        if kind == "frameBinary":
            payload = read_exact(process.stdout, header["payloadLen"])
            if not any(payload):
                continue
            if reject is not None and payload == reject:
                continue
            return (header["size"]["width"], header["size"]["height"], payload)
        elif kind == "cursorBinary":
            read_exact(process.stdout, header["payloadLen"])
        elif kind in ("connectionFailure", "error"):
            print("failure:", json.dumps(header)[:200])
            return None
        elif kind == "status":
            print("status:", header.get("status"))
    return None


def run(port, prefix):
    connect = {
        "type": "startConnect",
        "protocol": "spice",
        "endpoint": {"host": "127.0.0.1", "port": port},
        "passwordAvailable": False,
        "usernameAvailable": False,
        "size": {"width": 1280, "height": 800},
        "readOnly": False,
        "sessionOptions": {
            "audio": {"playback": False, "capture": False},
            "clipboard": {"text": True, "images": False, "files": False},
        },
    }
    process = subprocess.Popen(
        [BRIDGE],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
    )
    send(process, connect)

    first = read_frame(process, 15)
    result = {"port": port, "connected": first is not None}
    if first is None:
        print(json.dumps(result, indent=2))
        process.kill()
        err = process.stderr.read().decode(errors="replace").strip()
        if err:
            print("stderr:", err[:400])
        return

    def save(image, index):
        width, height, payload = image
        path = f"{prefix}-frame{index}.png"
        Image.frombytes("RGBA", (width, height), payload).save(path)
        return path, f"{width}x{height}"

    path0, size0 = save(first, 0)
    result.update({"frame0": path0, "size0": size0})

    # Type into whatever has focus on the guest side. The protocol names keys,
    # not scancodes: {"type":"key","key":{"code":"a"},"state":"pressed"}.
    for name in ("a", "b", "c", "enter"):
        key = {
            "code": name,
            "text": None,
            "alt": False,
            "ctrl": False,
            "shift": False,
            "meta": False,
        }
        for state in ("pressed", "released"):
            send(process, {"type": "key", "key": key, "state": state})

    second = read_frame(process, 12, reject=first[2])
    if second is None:
        result["changed"] = False
        result["second_frame"] = "timeout"
    else:
        path1, size1 = save(second, 1)
        result.update(
            {
                "frame1": path1,
                "size1": size1,
                "changed": second[2] != first[2],
            }
        )
    print(json.dumps(result, indent=2))

    try:
        process.stdin.close()
    except Exception:
        pass
    process.kill()
    err = process.stderr.read().decode(errors="replace").strip()
    if err:
        print("stderr:", err[:400])


if __name__ == "__main__":
    run(int(sys.argv[1]), sys.argv[2] if len(sys.argv) > 2 else r"E:\workspace\tools\verify")
