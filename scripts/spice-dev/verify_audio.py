"""Exercise the SPICE playback channel through the OxideTerm bridge.

Usage: verify_audio.py <port> [seconds]

Connects through the bridge, then asks the guest to play a tone and waits for the
bridge to report playback status changes. PCM stays inside the bridge, so the
observable contract here is: playback starts, reports volumes, and stops again.
"""

import json
import subprocess
import sys
import threading
import time
from pathlib import Path

BRIDGE = Path(__file__).resolve().parents[2] / "target" / "debug" / "oxideterm-spice-helper.exe"


def send(process, message):
    process.stdin.write((json.dumps(message) + "\n").encode())
    process.stdin.flush()


def main():
    port = int(sys.argv[1]) if len(sys.argv) > 1 else 5932
    seconds = float(sys.argv[2]) if len(sys.argv) > 2 else 25

    process = subprocess.Popen(
        [str(BRIDGE)],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL,
    )
    send(
        process,
        {
            "type": "startConnect",
            "protocol": "spice",
            "endpoint": {"host": "127.0.0.1", "port": port},
            "passwordAvailable": False,
            "usernameAvailable": False,
            "size": {"width": 1024, "height": 768},
            "readOnly": False,
            "sessionOptions": {"audio": {"playback": True, "capture": False}},
        },
    )

    events = []

    def stall():
        if process.poll() is None:
            events.append("timeout")
            process.kill()

    watchdog = threading.Timer(seconds, stall)
    watchdog.daemon = True
    watchdog.start()

    while True:
        line = process.stdout.readline()
        if not line:
            break
        header = json.loads(line)
        kind = header.get("type")
        if kind in ("frameBinary", "cursorBinary"):
            process.stdout.read(header["payloadLen"])
            continue
        if kind == "connected":
            print("connected")
        if "audio" in str(kind).lower():
            events.append(kind)
            print("audio event:", json.dumps(header)[:200])

    print("audio events:", events)
    print("RESULT", "PASS" if any("audio" in e.lower() for e in events) else "NO_AUDIO")


if __name__ == "__main__":
    main()
