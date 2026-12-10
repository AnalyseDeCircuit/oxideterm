#!/usr/bin/env python3
"""Launch OxideTerm with an isolated demo profile, capture its window, and frame it.

Never reads or modifies the user's real ~/.oxideterm directory. Seeds a
temporary HOME with sanitized demo connections and deterministic window
geometry, captures the native macOS window via `screencapture -l <windowID>`,
and applies the standard 3820x2232 README studio backdrop via
`scripts/frame_screenshots.py`.

Requirements:
    - macOS with Screen Recording permission for the invoking terminal
    - Pillow and numpy (used by scripts/frame_screenshots.py)
    - An already-built OxideTerm binary (installed app or local target binary)

Examples:
    # Capture Welcome screen (dark UI + light studio backdrop)
    python3 scripts/capture_screenshots.py -o docs/screenshots/welcome.png

    # Interactive mode: keep demo window open, navigate freely, snap on Enter
    python3 scripts/capture_screenshots.py --interactive --out-dir /tmp/shots

    # Light theme + Simplified Chinese + dark studio backdrop
    python3 scripts/capture_screenshots.py --scheme light --language zh-CN \\
        -o /tmp/welcome-zh-light.png

    # Custom wallpaper + fixed window size
    python3 scripts/capture_screenshots.py --wallpaper ~/Pictures/bg.png \\
        --interactive --out-dir /tmp/shots
"""

from __future__ import annotations

import argparse
import getpass
import json
import os
from pathlib import Path
import shutil
import signal
import subprocess
import sys
import tempfile
import time
from typing import Optional

SCRIPT_DIR = Path(__file__).resolve().parent
REPO_ROOT = SCRIPT_DIR.parent
DEFAULT_FIXTURE = SCRIPT_DIR / "screenshots" / "demo-fixture.json"

# Logical dimensions that produce a 3420x1986 window at 2x Retina, matching the
# 3820x2232 README studio frame with 200px horizontal and ~120px vertical margin.
DEFAULT_WINDOW_WIDTH = 1710
DEFAULT_WINDOW_HEIGHT = 993

VALID_LANGUAGES = (
    "en",
    "zh-CN",
    "zh-TW",
    "ja",
    "ko",
    "de",
    "es-ES",
    "fr-FR",
    "it",
    "pt-BR",
    "vi",
)

# Built-in shortcuts available via macOS System Events in batch --views mode.
VIEW_SHORTCUTS = {
    "welcome": None,
    "settings": 'keystroke "," using command down',
    "new-connection": 'keystroke "n" using command down',
    "command-palette": 'keystroke "k" using command down',
}

SWIFT_FIND_WINDOW_ID = r"""
import CoreGraphics
import Foundation

guard CommandLine.arguments.count >= 2,
      let targetPid = Int32(CommandLine.arguments[1]) else {
    exit(2)
}

let options: CGWindowListOption = [.optionOnScreenOnly, .excludeDesktopElements]
guard let list = CGWindowListCopyWindowInfo(options, kCGNullWindowID) as? [[String: Any]] else {
    exit(1)
}

var bestId: Int? = nil
var bestW: Int = 0
var bestH: Int = 0
var bestArea: Double = 0

for info in list {
    guard let pid = info[kCGWindowOwnerPID as String] as? Int32, pid == targetPid else {
        continue
    }
    let layer = info[kCGWindowLayer as String] as? Int ?? -1
    guard layer == 0 else { continue }
    guard let wid = info[kCGWindowNumber as String] as? Int else { continue }
    let bounds = info[kCGWindowBounds as String] as? [String: Any]
    let w = bounds?["Width"] as? Double ?? 0
    let h = bounds?["Height"] as? Double ?? 0
    if w >= 200 && h >= 200 && (w * h) > bestArea {
        bestArea = w * h
        bestId = wid
        bestW = Int(w.rounded())
        bestH = Int(h.rounded())
    }
}

if let wid = bestId {
    print("\(wid) \(bestW) \(bestH)")
    exit(0)
}
exit(1)
"""


def find_default_app_binary() -> Optional[Path]:
    """Locate an already-built OxideTerm binary without triggering compilation."""
    candidates = [
        REPO_ROOT / "target" / "release" / "oxideterm-gpui-app",
        REPO_ROOT / "target" / "debug" / "oxideterm-gpui-app",
        Path("/Applications/OxideTerm.app/Contents/MacOS/oxideterm-native"),
    ]
    for candidate in candidates:
        if candidate.is_file() and os.access(candidate, os.X_OK):
            return candidate
    return None


def resolve_backdrop(backdrop_arg: str, scheme: str) -> Optional[str]:
    if backdrop_arg == "none":
        return None
    if backdrop_arg == "auto":
        return "light" if scheme == "dark" else "dark"
    return backdrop_arg


def build_demo_settings(
    *,
    language: str,
    scheme: str,
    theme: Optional[str],
    window_width: int,
    window_height: int,
    wallpaper_path: Optional[Path],
    wallpaper_opacity: float,
    wallpaper_blur: int,
) -> dict:
    """Create a partial settings.json merged onto PersistedSettings defaults."""
    resolved_theme = theme or ("default" if scheme == "dark" else "code-light")
    terminal_cfg: dict = {}
    if wallpaper_path is not None:
        terminal_cfg["backgroundImage"] = str(wallpaper_path)
        terminal_cfg["backgroundOpacity"] = wallpaper_opacity
        terminal_cfg["backgroundBlur"] = wallpaper_blur

    settings = {
        "general": {
            "language": language,
            "autoCheckUpdates": False,
            "offlineMode": True,
        },
        "appearance": {
            "theme": resolved_theme,
            "followSystemAppearance": False,
            "manualScheme": scheme,
            "sidebarCollapsedDefault": False,
            "showWindowTitlebar": True,
        },
        "windowUI": {
            "normalBounds": {
                "x": 80,
                "y": 60,
                "width": window_width,
                "height": window_height,
            },
            "maximized": False,
            "fullscreen": False,
        },
        "onboardingDisclaimerAccepted": True,
        "onboardingCompleted": True,
    }
    if terminal_cfg:
        settings["terminal"] = terminal_cfg
    return settings


def stage_isolated_home(
    temp_home: Path,
    fixture_path: Path,
    *,
    language: str,
    scheme: str,
    theme: Optional[str],
    window_width: int,
    window_height: int,
    wallpaper: Optional[Path],
    wallpaper_opacity: float,
    wallpaper_blur: int,
) -> Path:
    """Populate a clean temporary HOME/.oxideterm directory from the demo fixture."""
    data_dir = temp_home / ".oxideterm"
    data_dir.mkdir(parents=True, exist_ok=True)

    staged_wallpaper: Optional[Path] = None
    if wallpaper is not None:
        if not wallpaper.is_file():
            raise FileNotFoundError(f"Wallpaper file not found: {wallpaper}")
        staged_wallpaper = data_dir / f"demo-wallpaper{wallpaper.suffix}"
        shutil.copy2(wallpaper, staged_wallpaper)

    settings = build_demo_settings(
        language=language,
        scheme=scheme,
        theme=theme,
        window_width=window_width,
        window_height=window_height,
        wallpaper_path=staged_wallpaper,
        wallpaper_opacity=wallpaper_opacity,
        wallpaper_blur=wallpaper_blur,
    )
    (data_dir / "settings.json").write_text(
        json.dumps(settings, indent=2, ensure_ascii=False) + "\n",
        encoding="utf-8",
    )

    if not fixture_path.is_file():
        raise FileNotFoundError(f"Demo fixture not found: {fixture_path}")
    shutil.copy2(fixture_path, data_dir / "connections.json")
    return data_dir


def compile_window_finder(scratch_dir: Path) -> Path:
    """Compile a tiny native helper to resolve a PID's main CGWindowID."""
    src = scratch_dir / "find_wid.swift"
    bin_path = scratch_dir / "find_wid"
    src.write_text(SWIFT_FIND_WINDOW_ID, encoding="utf-8")
    subprocess.run(
        ["swiftc", "-O", str(src), "-o", str(bin_path)],
        check=True,
        capture_output=True,
        text=True,
    )
    return bin_path


def wait_for_window_id(finder_bin: Path, pid: int, timeout_s: float) -> tuple[int, int, int]:
    """Poll until the launched OxideTerm process exposes a visible main window."""
    deadline = time.monotonic() + timeout_s
    while time.monotonic() < deadline:
        proc = subprocess.run(
            [str(finder_bin), str(pid)],
            capture_output=True,
            text=True,
        )
        parts = proc.stdout.strip().split()
        if proc.returncode == 0 and len(parts) == 3 and all(p.isdigit() for p in parts):
            return int(parts[0]), int(parts[1]), int(parts[2])
        time.sleep(0.25)
    raise TimeoutError(
        f"Timed out after {timeout_s:.1f}s waiting for OxideTerm window (pid={pid})."
    )


def send_shortcut(pid: int, applescript_action: str) -> None:
    """Focus the demo window by PID and send a keyboard shortcut via System Events."""
    script = f"""
tell application "System Events"
    set frontmost of (first process whose unix id is {pid}) to true
    delay 0.25
    {applescript_action}
end tell
"""
    subprocess.run(["osascript", "-e", script], check=True)


def capture_window(window_id: int, raw_png: Path) -> None:
    """Capture a single macOS window including native rounded corners and shadow."""
    raw_png.parent.mkdir(parents=True, exist_ok=True)
    proc = subprocess.run(
        ["/usr/sbin/screencapture", "-l", str(window_id), "-x", str(raw_png)],
        capture_output=True,
        text=True,
    )
    if proc.returncode != 0 or not raw_png.is_file():
        stderr = proc.stderr.strip()
        raise RuntimeError(
            "screencapture failed. Ensure your terminal has Screen Recording permission "
            f"in System Settings > Privacy & Security. ({stderr})"
        )


def finalize_capture(
    raw_png: Path,
    dst_png: Path,
    backdrop: Optional[str],
    canvas_width: int,
    canvas_height: int,
    compress_level: int,
) -> None:
    """Either copy the raw capture or composite it onto the README studio backdrop."""
    dst_png.parent.mkdir(parents=True, exist_ok=True)
    if backdrop is None:
        shutil.copy2(raw_png, dst_png)
        size_mb = dst_png.stat().st_size / (1024 * 1024)
        print(f"Captured raw window -> {dst_png} ({size_mb:.2f} MB)")
        return

    sys.path.insert(0, str(SCRIPT_DIR))
    import frame_screenshots  # local sibling script

    w, h = frame_screenshots.frame_image(
        src_path=raw_png,
        dst_path=dst_png,
        backdrop_theme=backdrop,
        canvas_width=canvas_width,
        canvas_height=canvas_height,
        compress_level=compress_level,
    )
    size_mb = dst_png.stat().st_size / (1024 * 1024)
    print(f"Captured & framed -> {dst_png} ({w}x{h}, {backdrop}, {size_mb:.2f} MB)")


def cleanup_temp_vault_keychain(data_dir: Path) -> None:
    """Delete only the temporary vault entry created inside this isolated HOME."""
    vault_path = data_dir / "security" / "vault.enc"
    if not vault_path.is_file():
        return
    try:
        envelope = json.loads(vault_path.read_text(encoding="utf-8"))
        vault_id = envelope.get("vault_id")
    except Exception:
        return
    if not isinstance(vault_id, str) or not vault_id:
        return
    account = f"{getpass.getuser()}@{vault_id}"
    subprocess.run(
        [
            "/usr/bin/security",
            "delete-generic-password",
            "-s",
            "com.oxideterm.vault",
            "-a",
            account,
        ],
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )


def terminate_process(proc: subprocess.Popen[bytes]) -> None:
    if proc.poll() is not None:
        return
    proc.send_signal(signal.SIGTERM)
    try:
        proc.wait(timeout=4.0)
    except subprocess.TimeoutExpired:
        proc.kill()
        proc.wait(timeout=2.0)


def parse_args(argv: list[str]) -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description=(
            "Launch OxideTerm in an isolated demo profile, capture its macOS window, "
            "and frame it onto the standard README studio backdrop."
        )
    )
    parser.add_argument(
        "--app",
        type=Path,
        help="Path to OxideTerm binary (auto-detected if omitted)",
    )
    parser.add_argument(
        "--fixture",
        type=Path,
        default=DEFAULT_FIXTURE,
        help=f"Demo connections.json fixture (default: {DEFAULT_FIXTURE.relative_to(REPO_ROOT)})",
    )
    parser.add_argument(
        "-o",
        "--output",
        type=Path,
        help="Output PNG path for single-shot capture",
    )
    parser.add_argument(
        "--out-dir",
        type=Path,
        help="Output directory for --interactive or --views mode",
    )
    parser.add_argument(
        "--interactive",
        action="store_true",
        help="Keep demo window open and capture on Enter so you can switch pages manually",
    )
    parser.add_argument(
        "--views",
        nargs="+",
        choices=tuple(VIEW_SHORTCUTS.keys()),
        help="Automated shortcut-driven views to capture into --out-dir",
    )
    parser.add_argument(
        "--language",
        choices=VALID_LANGUAGES,
        default="en",
        help="UI language for the demo session (default: en)",
    )
    parser.add_argument(
        "--scheme",
        choices=("dark", "light"),
        default="dark",
        help="UI color scheme (default: dark)",
    )
    parser.add_argument(
        "--theme",
        help="Explicit theme ID (defaults to 'default' for dark, 'code-light' for light)",
    )
    parser.add_argument(
        "--backdrop",
        choices=("auto", "light", "dark", "none"),
        default="auto",
        help="Studio backdrop: auto picks opposite of --scheme (default: auto)",
    )
    parser.add_argument(
        "--wallpaper",
        type=Path,
        help="Optional background image path to display in the demo session",
    )
    parser.add_argument(
        "--wallpaper-opacity",
        type=float,
        default=0.35,
        help="Wallpaper opacity when --wallpaper is set (default: 0.35)",
    )
    parser.add_argument(
        "--wallpaper-blur",
        type=int,
        default=0,
        help="Wallpaper blur radius when --wallpaper is set (default: 0)",
    )
    parser.add_argument(
        "--window-width",
        type=int,
        default=DEFAULT_WINDOW_WIDTH,
        help=f"Logical window width (default: {DEFAULT_WINDOW_WIDTH})",
    )
    parser.add_argument(
        "--window-height",
        type=int,
        default=DEFAULT_WINDOW_HEIGHT,
        help=f"Logical window height (default: {DEFAULT_WINDOW_HEIGHT})",
    )
    parser.add_argument(
        "--canvas-width",
        type=int,
        default=3820,
        help="Framed canvas width in pixels (default: 3820)",
    )
    parser.add_argument(
        "--canvas-height",
        type=int,
        default=2232,
        help="Framed canvas height in pixels (default: 2232)",
    )
    parser.add_argument(
        "--wait",
        type=float,
        default=2.0,
        help="Seconds to wait after window appears before capturing (default: 2.0)",
    )
    parser.add_argument(
        "--timeout",
        type=float,
        default=15.0,
        help="Maximum seconds to wait for the window to appear (default: 15.0)",
    )
    parser.add_argument(
        "--compress-level",
        type=int,
        default=9,
        choices=range(0, 10),
        metavar="0-9",
        help="Lossless PNG compression level (default: 9)",
    )
    parser.add_argument(
        "--keep-temp",
        action="store_true",
        help="Keep the temporary HOME directory after exit for inspection",
    )
    args = parser.parse_args(argv)

    if args.interactive or args.views:
        if not args.out_dir:
            parser.error("--out-dir is required with --interactive or --views.")
        if args.output:
            parser.error("Use --out-dir instead of --output with --interactive or --views.")
    elif not args.output:
        parser.error("Specify -o/--output, or use --interactive / --views with --out-dir.")

    return args


def main(argv: list[str]) -> int:
    if sys.platform != "darwin":
        print("capture_screenshots.py requires macOS (screencapture -l).", file=sys.stderr)
        return 1

    args = parse_args(argv)
    app_bin = args.app or find_default_app_binary()
    if app_bin is None or not app_bin.is_file():
        print(
            "OxideTerm binary not found. Pass --app /path/to/oxideterm-native "
            "or install OxideTerm.app.",
            file=sys.stderr,
        )
        return 1

    backdrop = resolve_backdrop(args.backdrop, args.scheme)
    temp_root = Path(tempfile.mkdtemp(prefix="oxideterm-demo-shots-"))
    temp_home = temp_root / "home"
    helper_dir = temp_root / "helper"
    raw_dir = temp_root / "raw"
    helper_dir.mkdir(parents=True, exist_ok=True)
    raw_dir.mkdir(parents=True, exist_ok=True)

    proc: Optional[subprocess.Popen[bytes]] = None
    data_dir: Optional[Path] = None
    try:
        data_dir = stage_isolated_home(
            temp_home,
            args.fixture,
            language=args.language,
            scheme=args.scheme,
            theme=args.theme,
            window_width=args.window_width,
            window_height=args.window_height,
            wallpaper=args.wallpaper,
            wallpaper_opacity=args.wallpaper_opacity,
            wallpaper_blur=args.wallpaper_blur,
        )
        finder_bin = compile_window_finder(helper_dir)

        env = os.environ.copy()
        env["HOME"] = str(temp_home)
        env["OXIDETERM_OFFLINE"] = "1"
        print(f"Launching isolated demo OxideTerm ({app_bin})...")
        proc = subprocess.Popen(
            [str(app_bin), "--offline"],
            env=env,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )

        window_id, actual_w, actual_h = wait_for_window_id(
            finder_bin, proc.pid, timeout_s=args.timeout
        )
        time.sleep(args.wait)
        print(
            f"Demo window ready (pid={proc.pid}, windowID={window_id}, "
            f"actual={actual_w}x{actual_h}, requested={args.window_width}x{args.window_height}, "
            f"scheme={args.scheme}, lang={args.language})"
        )

        if args.interactive:
            index = 1
            print(
                "\nSwitch to any page/dialog inside the demo OxideTerm window.\n"
                "Press Enter to capture (or type a filename stem like 'session-manager'); "
                "type 'q' to finish."
            )
            while True:
                try:
                    entry = input(f"[shot #{index}] name (Enter=shot-{index}, q=quit): ").strip()
                except EOFError:
                    break
                if entry.lower() in {"q", "quit", "exit"}:
                    break
                stem = entry[:-4] if entry.lower().endswith(".png") else (entry or f"shot-{index}")
                raw_png = raw_dir / f"{stem}.png"
                dst_png = args.out_dir / f"{stem}.png"
                capture_window(window_id, raw_png)
                finalize_capture(
                    raw_png,
                    dst_png,
                    backdrop,
                    args.canvas_width,
                    args.canvas_height,
                    args.compress_level,
                )
                index += 1
        elif args.views:
            for view in args.views:
                shortcut = VIEW_SHORTCUTS[view]
                if shortcut:
                    send_shortcut(proc.pid, shortcut)
                    time.sleep(0.8)
                raw_png = raw_dir / f"{view}.png"
                dst_png = args.out_dir / f"{view}.png"
                capture_window(window_id, raw_png)
                finalize_capture(
                    raw_png,
                    dst_png,
                    backdrop,
                    args.canvas_width,
                    args.canvas_height,
                    args.compress_level,
                )
                if view in {"new-connection", "command-palette"}:
                    send_shortcut(proc.pid, "key code 53")  # Escape
                    time.sleep(0.3)
        else:
            raw_png = raw_dir / "capture.png"
            capture_window(window_id, raw_png)
            finalize_capture(
                raw_png,
                args.output,
                backdrop,
                args.canvas_width,
                args.canvas_height,
                args.compress_level,
            )
        return 0
    finally:
        if proc is not None:
            terminate_process(proc)
        if data_dir is not None:
            cleanup_temp_vault_keychain(data_dir)
        if args.keep_temp:
            print(f"Kept temporary demo profile at: {temp_root}")
        else:
            shutil.rmtree(temp_root, ignore_errors=True)


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
