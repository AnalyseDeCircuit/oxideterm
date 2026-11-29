"""Exercise the helper file-transfer channel through the OxideTerm bridge.

Usage: verify_file_transfer.py <port> [guest-agent-expected]

The guest used for pointer/desktop work is a console-only VM, so its agent is
not running. That still exercises the whole host-side chain: the bridge must
start the transfer, pace the chunks and turn the helper's refusal into a neutral
failure event instead of hanging.
"""

import json
import subprocess
import threading
import sys
import tempfile
import time
from pathlib import Path

BRIDGE = Path(__file__).resolve().parents[2] / "target" / "debug" / "oxideterm-spice-helper.exe"


def send(process, message):
    process.stdin.write((json.dumps(message) + "\n").encode())
    process.stdin.flush()


def main():
    port = int(sys.argv[1]) if len(sys.argv) > 1 else 5932
    payload = tempfile.NamedTemporaryFile(suffix=".txt", delete=False)
    payload.write(b"oxide" * 128)
    payload.close()
    path = payload.name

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
        },
    )

    events = []
    deadline = time.time() + 45
    sent = False

    # The frame payload is binary and interleaved with the framed lines, so the
    # protocol has to be read sequentially. A watchdog kills the bridge when the
    # transfer stalls, which turns the block into a readable timeout instead.
    def stall():
        if process.poll() is None:
            events.append("timeout")
            process.kill()

    watchdog = threading.Timer(45, stall)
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
        events.append(kind)
        if kind == "connected" and not sent:
            send(
                process,
                {
                    "type": "clipboardFiles",
                    "transferId": "probe-transfer",
                    "paths": [path],
                },
            )
            sent = True
        if kind in ("fileTransferCompleted", "fileTransferFailed", "vncFileTransferFailed"):
            events.append(json.dumps(header))
            break

    watchdog.cancel()

    process.stdin.close()
    print(json.dumps({"events": events}, indent=2))
    try:
        process.wait(timeout=5)
    except subprocess.TimeoutExpired:
        process.kill()
        process.wait(timeout=5)
    Path(path).unlink(missing_ok=True)


if __name__ == "__main__":
    main()
