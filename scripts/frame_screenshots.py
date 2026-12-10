#!/usr/bin/env python3
"""Composite OxideTerm window screenshots onto matching studio backdrops.

Matches the repository's 3820x2232 README screenshot framing (32px dot grid
with warm bottom-left and cool top-right ambient lighting), supporting both
a light studio backdrop for dark-theme windows and a dark counterpart for
light-theme windows.

Dependencies: Pillow, numpy.

Examples:
    python3 scripts/frame_screenshots.py raw.png -o docs/screenshots/dashboard.png
    python3 scripts/frame_screenshots.py a.png b.png --out-dir docs/screenshots --backdrop light
    python3 scripts/frame_screenshots.py light-ui.png -o docs/screenshots/out.png --backdrop dark
"""

from __future__ import annotations

import argparse
from pathlib import Path
import sys
from typing import Tuple

import numpy as np
from PIL import Image

DEFAULT_CANVAS_WIDTH = 3820
DEFAULT_CANVAS_HEIGHT = 2232
DEFAULT_MIN_MARGIN_X = 200
DEFAULT_MIN_MARGIN_Y = 120
DOT_PITCH = 32.0
DOT_OFFSET = 22.0


def build_backdrop(width: int, height: int, theme: str) -> np.ndarray:
    """Render the studio gradient + 32px dot-grid backdrop as uint8 RGB."""
    yy, xx = np.mgrid[0:height, 0:width].astype(np.float32)
    nx = xx / float(width)
    ny = yy / float(height)

    # Radial ambient glows matching the existing README screenshot framing:
    # warm copper/amber near bottom-left, cool teal/sky near top-right.
    d_warm = ((nx - 0.04) / 0.48) ** 2 + ((ny - 0.84) / 0.56) ** 2
    g_warm = np.exp(-d_warm * 1.45)
    d_cool = ((nx - 0.94) / 0.52) ** 2 + ((ny - 0.14) / 0.56) ** 2
    g_cool = np.exp(-d_cool * 1.35)

    if theme == "light":
        base_r = 244.0 - 5.0 * ny + 2.0 * (1.0 - nx)
        base_g = 247.0 - 4.0 * ny
        base_b = 251.0 - 2.0 * ny + 2.0 * nx

        d_mid = ((nx - 0.78) / 0.45) ** 2 + ((ny - 0.92) / 0.45) ** 2
        g_mid = np.exp(-d_mid * 1.6)

        r = (
            base_r
            + g_warm * (248.0 - base_r) * 0.64
            + g_cool * (196.0 - base_r) * 0.58
            + g_mid * (216.0 - base_r) * 0.28
        )
        g = (
            base_g
            + g_warm * (212.0 - base_g) * 0.64
            + g_cool * (222.0 - base_g) * 0.58
            + g_mid * (224.0 - base_g) * 0.28
        )
        b = (
            base_b
            + g_warm * (182.0 - base_b) * 0.64
            + g_cool * (248.0 - base_b) * 0.58
            + g_mid * (245.0 - base_b) * 0.28
        )
        dot_rgb = (100.0, 116.0, 140.0)
        dot_opacity = 0.16
    elif theme == "dark":
        base_r = 27.0 + 4.0 * (1.0 - nx) - 4.0 * ny
        base_g = 43.0 + 4.0 * nx - 3.0 * ny
        base_b = 54.0 + 6.0 * nx - 3.0 * ny

        r = base_r + g_warm * (122.0 - base_r) * 0.92 + g_cool * (28.0 - base_r) * 0.78
        g = base_g + g_warm * (62.0 - base_g) * 0.92 + g_cool * (88.0 - base_g) * 0.78
        b = base_b + g_warm * (33.0 - base_b) * 0.92 + g_cool * (116.0 - base_b) * 0.78
        dot_rgb = (190.0, 205.0, 222.0)
        dot_opacity = 0.12
    else:
        raise ValueError(f"Unsupported backdrop theme: {theme}")

    ox = (xx - DOT_OFFSET) % DOT_PITCH
    oy = (yy - DOT_OFFSET) % DOT_PITCH
    dx = np.minimum(ox, DOT_PITCH - ox)
    dy = np.minimum(oy, DOT_PITCH - oy)
    dist = np.sqrt(dx * dx + dy * dy)
    dot_alpha = np.clip((2.1 - dist) / 1.1, 0.0, 1.0) * dot_opacity

    r = r * (1.0 - dot_alpha) + dot_rgb[0] * dot_alpha
    g = g * (1.0 - dot_alpha) + dot_rgb[1] * dot_alpha
    b = b * (1.0 - dot_alpha) + dot_rgb[2] * dot_alpha

    return np.clip(np.round(np.stack([r, g, b], axis=2)), 0, 255).astype(np.uint8)


def detect_window_bounds(rgba: np.ndarray) -> Tuple[int, int, int, int]:
    """Locate the opaque window rectangle inside a macOS screencapture PNG."""
    opaque = rgba[:, :, 3] > 250
    ys, xs = np.where(opaque)
    if len(xs) == 0:
        h, w, _ = rgba.shape
        return 0, 0, w, h
    return int(xs.min()), int(ys.min()), int(xs.max()) + 1, int(ys.max()) + 1


def frame_image(
    src_path: Path,
    dst_path: Path,
    backdrop_theme: str,
    canvas_width: int,
    canvas_height: int,
    compress_level: int,
) -> Tuple[int, int]:
    """Composite a single window screenshot onto the studio backdrop."""
    fg = np.array(Image.open(src_path).convert("RGBA"))
    fh, fw, _ = fg.shape
    wx0, wy0, wx1, wy1 = detect_window_bounds(fg)
    win_w = wx1 - wx0
    win_h = wy1 - wy0

    # Expand canvas automatically if the captured window exceeds the default frame.
    out_w = max(canvas_width, win_w + DEFAULT_MIN_MARGIN_X * 2)
    out_h = max(canvas_height, win_h + DEFAULT_MIN_MARGIN_Y * 2)

    backdrop = build_backdrop(out_w, out_h, backdrop_theme).astype(np.float32)

    # Center the opaque window rectangle inside the canvas while preserving its
    # surrounding native macOS drop shadow.
    target_wx0 = (out_w - win_w) // 2
    target_wy0 = (out_h - win_h) // 2
    paste_x = target_wx0 - wx0
    paste_y = target_wy0 - wy0

    src_x0 = max(0, -paste_x)
    src_y0 = max(0, -paste_y)
    dst_x0 = max(0, paste_x)
    dst_y0 = max(0, paste_y)
    copy_w = min(fw - src_x0, out_w - dst_x0)
    copy_h = min(fh - src_y0, out_h - dst_y0)

    a = fg[src_y0 : src_y0 + copy_h, src_x0 : src_x0 + copy_w, 3:4].astype(np.float32) / 255.0
    fg_rgb = fg[src_y0 : src_y0 + copy_h, src_x0 : src_x0 + copy_w, :3].astype(np.float32)

    roi = backdrop[dst_y0 : dst_y0 + copy_h, dst_x0 : dst_x0 + copy_w, :]
    backdrop[dst_y0 : dst_y0 + copy_h, dst_x0 : dst_x0 + copy_w, :] = roi * (1.0 - a) + fg_rgb * a

    dst_path.parent.mkdir(parents=True, exist_ok=True)
    out_img = Image.fromarray(np.clip(np.round(backdrop), 0, 255).astype(np.uint8), mode="RGB")
    out_img.save(dst_path, format="PNG", optimize=True, compress_level=compress_level)
    return out_w, out_h


def parse_args(argv: list[str]) -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description="Frame OxideTerm window screenshots on a matching studio backdrop."
    )
    parser.add_argument("inputs", nargs="+", type=Path, help="Input PNG screenshot(s)")
    parser.add_argument(
        "-o",
        "--output",
        type=Path,
        help="Output PNG path (single-input mode only)",
    )
    parser.add_argument(
        "--out-dir",
        type=Path,
        help="Output directory for batch mode (keeps input basenames)",
    )
    parser.add_argument(
        "--backdrop",
        choices=("light", "dark"),
        default="light",
        help="Backdrop theme: light for dark-theme UI, dark for light-theme UI (default: light)",
    )
    parser.add_argument(
        "--width",
        type=int,
        default=DEFAULT_CANVAS_WIDTH,
        help=f"Minimum canvas width in pixels (default: {DEFAULT_CANVAS_WIDTH})",
    )
    parser.add_argument(
        "--height",
        type=int,
        default=DEFAULT_CANVAS_HEIGHT,
        help=f"Minimum canvas height in pixels (default: {DEFAULT_CANVAS_HEIGHT})",
    )
    parser.add_argument(
        "--compress-level",
        type=int,
        default=9,
        choices=range(0, 10),
        metavar="0-9",
        help="Lossless PNG compression level (default: 9)",
    )
    args = parser.parse_args(argv)

    if args.output and args.out_dir:
        parser.error("Use either --output or --out-dir, not both.")
    if args.output and len(args.inputs) != 1:
        parser.error("--output can only be used with a single input file.")
    if not args.output and not args.out_dir:
        parser.error("Specify --output (for one file) or --out-dir (for batch mode).")
    return args


def main(argv: list[str]) -> int:
    args = parse_args(argv)
    for src in args.inputs:
        if not src.is_file():
            print(f"Input file not found: {src}", file=sys.stderr)
            return 1
        dst = args.output if args.output else args.out_dir / src.name
        w, h = frame_image(
            src_path=src,
            dst_path=dst,
            backdrop_theme=args.backdrop,
            canvas_width=args.width,
            canvas_height=args.height,
            compress_level=args.compress_level,
        )
        size_mb = dst.stat().st_size / (1024 * 1024)
        print(f"Framed {src.name} -> {dst} ({w}x{h}, {args.backdrop}, {size_mb:.2f} MB)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
