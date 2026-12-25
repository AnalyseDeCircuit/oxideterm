#!/usr/bin/env python3
"""Repack the four original Maple Mono NF CN subset TTFs for the desktop app."""

import argparse
import hashlib
import subprocess
import tempfile
from pathlib import Path


DEST = (
    Path(__file__).resolve().parents[2]
    / "crates/app/oxideterm-gpui-app/resources/fonts/MapleMono"
)
STYLES = ("Regular", "Bold", "Italic", "BoldItalic")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path, help="Directory of original subset TTFs")
    args = parser.parse_args()
    sources = [args.source / f"MapleMono-NF-CN-Subset-{style}.ttf" for style in STYLES]
    for source in sources:
        if not source.is_file():
            parser.error(f"Missing font: {source}")

    # Do not replace any face until all four have round-tripped successfully.
    with tempfile.TemporaryDirectory(dir=DEST) as tmp:
        records = []
        for source in sources:
            original = source.read_bytes()
            frame = Path(tmp) / (source.name + ".zst")
            # Pass a regular file, not stdin: the runtime needs the frame content size.
            subprocess.run(
                ["zstd", "-q", "--single-thread", "-19", "-o", frame, "--", source],
                check=True,
            )
            decoded = subprocess.check_output(["zstd", "-qdc", "--", frame])
            if decoded != original or frame.stat().st_size >= len(original):
                raise SystemExit(f"Invalid or oversized frame for {source.name}")
            records.append(f"{hashlib.sha256(original).hexdigest()}  {source.name}\n")

        (Path(tmp) / "SHA256SUMS").write_bytes("".join(records).encode("ascii"))
        for asset in Path(tmp).iterdir():
            asset.replace(DEST / asset.name)


if __name__ == "__main__":
    main()
