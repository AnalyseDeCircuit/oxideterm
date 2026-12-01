"""Temporary diagnostic: print every bridge event while a tone plays in the guest."""

import json
import subprocess
import sys
import threading
import time
from pathlib import Path

BRIDGE = Path(__file__).resolve().parents[2] / "target" / "debug" / "oxideterm-spice-helper.exe"


def main():
    seconds = float(sys.argv[1]) if len(sys.argv) > 1 else 12.0
    process = subprocess.Popen(
        [str(BRIDGE)],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
    )
    process.stdin.write(
        (
            json.dumps(
                {
                    "type": "startConnect",
                    "protocol": "spice",
                    "endpoint": {"host": "127.0.0.1", "port": 5932},
                    "passwordAvailable": False,
                    "usernameAvailable": False,
                    "size": {"width": 1024, "height": 768},
                    "readOnly": False,
                    "sessionOptions": {"audio": {"playback": True, "capture": False}},
                }
            )
            + "\n"
        ).encode()
    )
    process.stdin.flush()

    deadline = time.time() + seconds
    threading.Thread(
        target=lambda: (time.sleep(seconds), process.kill()), daemon=True
    ).start()
    while time.time() < deadline:
        line = process.stdout.readline()
        if not line:
            break
        raw = line.strip()
        if not raw:
            continue
        try:
            header = json.loads(raw)
        except json.JSONDecodeError:
            print("RAW", raw[:160].decode("utf-8", "replace"))
            continue
        kind = header.get("type")
        if kind in ("frameBinary", "cursorBinary"):
            process.stdout.read(header["payloadLen"])
            continue
        print("EVENT", json.dumps(header)[:220])


if __name__ == "__main__":
    main()
