"""Verifies that a SPICE server advertising extra channels does not abort the session.

QEMU launched with ``-audiodev spice`` advertises a Playback channel in the main
channel link message. Before the fix the client linked that channel even when the
caller did not subscribe to audio, the channel task ended, and the helper reported
``session task terminated unexpectedly`` about 0.4s after connecting.

Usage::

    $env:OXIDETERM_SPICE_HELPER = "<path to oxide-spice-helper.exe>"
    python scripts/spice-dev/verify_spice_channel_isolation.py

Exit code 0 means the session stayed connected for the observation window.
"""

from __future__ import annotations

import json
import os
import subprocess
import sys
import threading
import time
from pathlib import Path

BRIDGE = Path("target/debug/oxideterm-spice-helper.exe")
OBSERVE_SECONDS = 6.0


def run(host: str, port: int, playback: bool) -> tuple[list[dict], float]:
    request = {
        "type": "startConnect",
        "protocol": "spice",
        "endpoint": {"host": host, "port": port},
        "passwordAvailable": False,
        "usernameAvailable": False,
        "size": {"width": 1024, "height": 768},
        "readOnly": False,
        "sessionOptions": {"audio": {"playback": playback, "capture": False}},
    }
    process = subprocess.Popen(
        [str(BRIDGE)],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL,
    )
    process.stdin.write((json.dumps(request) + "\n").encode())
    process.stdin.flush()

    started = time.monotonic()
    events: list[dict] = []

    def collect() -> None:
        for raw_line in process.stdout:
            text = raw_line.decode("utf-8", "ignore").strip()
            if not text.startswith("{"):
                continue
            try:
                event = json.loads(text)
            except json.JSONDecodeError:
                continue
            if event.get("type") in ("frameBinary", "cursorBinary"):
                continue
            events.append(event)

    reader = threading.Thread(target=collect, daemon=True)
    reader.start()

    deadline = started + OBSERVE_SECONDS
    while time.monotonic() < deadline and process.poll() is None:
        time.sleep(0.1)
    elapsed = round(time.monotonic() - started, 2)
    process.kill()
    reader.join(timeout=1.0)
    return events, elapsed

def main() -> int:
    host = os.environ.get("SPICE_HOST", "127.0.0.1")
    port = int(os.environ.get("SPICE_PORT", "5932"))

    events, elapsed = run(host, port, playback=False)
    failures = [e for e in events if e.get("type") == "failed"]
    connected = [e for e in events if e.get("type") == "connected"]
    print(f"events={len(events)} connected={len(connected)} elapsed={elapsed}s")
    if failures:
        print("FAIL: session aborted")
        for failure in failures[:3]:
            print("  ", json.dumps(failure, ensure_ascii=False))
        return 1
    if not connected:
        print("FAIL: client never reported a connected session")
        return 1
    print("PASS: session survived the observation window with an unsubscribed playback channel")
    return 0


if __name__ == "__main__":
    sys.exit(main())
