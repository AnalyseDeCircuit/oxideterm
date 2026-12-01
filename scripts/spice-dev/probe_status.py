import json, os, subprocess, sys

exe = os.path.join("target", "debug", "oxideterm-spice-helper.exe")
req = {
    "type": "startConnect",
    "sessionId": 1,
    "protocol": "spice",
    "host": "127.0.0.1",
    "port": 5932,
    "readOnly": False,
    "sessionOptions": {"audio": {"playback": False, "capture": False}},
}
p = subprocess.Popen(
    [exe],
    stdin=subprocess.PIPE,
    stdout=subprocess.PIPE,
    stderr=subprocess.DEVNULL,
    bufsize=0,
)
p.stdin.write((json.dumps(req) + "\n").encode())
p.stdin.flush()
import time

deadline = time.time() + 8
buf = b""
while time.time() < deadline:
    chunk = os.read(p.stdout.fileno(), 65536)
    if not chunk:
        break
    buf += chunk
    while b"\n" in buf:
        line, buf = buf.split(b"\n", 1)
        text = line.decode("utf-8", "ignore").strip()
        if not text.startswith("{"):
            continue
        try:
            obj = json.loads(text)
        except Exception:
            continue
        kind = obj.get("type")
        if kind in ("frame", "audio", "audioBinary", "frameBinary"):
            continue
        print(json.dumps(obj, ensure_ascii=False)[:500], flush=True)
p.kill()
