#!/usr/bin/env python3
"""Prune stale Cargo build-dir-layout-v2 and incremental hash directories.

Cargo 1.100+ stores per-unit intermediate artifacts under
``<profile>/build/<pkg>/<hash>`` and incremental sessions under
``<profile>/incremental/<crate>-<hash>``. Because older hashes accumulate
indefinitely across lockfile updates and flag changes, this script removes
older duplicate hash directories while preserving each package's newest active
caches.
"""

from __future__ import annotations

import argparse
from collections import defaultdict
import os
from pathlib import Path
import shutil
import time


def format_bytes(num_bytes: int) -> str:
    value = float(num_bytes)
    for unit in ("B", "KiB", "MiB", "GiB", "TiB"):
        if value < 1024.0 or unit == "TiB":
            return f"{value:.2f} {unit}" if unit != "B" else f"{int(value)} B"
        value /= 1024.0
    return f"{num_bytes} B"


def is_cargo_hash_dir(name: str) -> bool:
    return len(name) >= 8 and all(ch in "0123456789abcdef" for ch in name)


def measure_tree(path: Path) -> tuple[float, int]:
    """Return (newest_mtime, total_bytes) across all files inside ``path``."""
    try:
        newest = path.lstat().st_mtime
    except OSError:
        return 0.0, 0
    total = 0
    for root, _dirs, files in os.walk(path, followlinks=False):
        for filename in files:
            filepath = os.path.join(root, filename)
            try:
                st = os.lstat(filepath)
            except OSError:
                continue
            if st.st_mtime > newest:
                newest = st.st_mtime
            total += st.st_size
    return newest, total


def discover_profile_dirs(target_dir: Path) -> list[Path]:
    """Find profile directories containing Cargo ``incremental/`` or ``build/``."""
    if not target_dir.is_dir():
        return []
    candidates: list[Path] = []
    seen: set[Path] = set()

    def maybe_add(profile_dir: Path) -> None:
        if profile_dir in seen or not profile_dir.is_dir() or profile_dir.is_symlink():
            return
        if (profile_dir / "incremental").is_dir() or (profile_dir / "build").is_dir():
            seen.add(profile_dir)
            candidates.append(profile_dir)

    for child in sorted(target_dir.iterdir()):
        if not child.is_dir() or child.is_symlink():
            continue
        maybe_add(child)
        # Also inspect target-triple subdirectories such as target/wasm32-unknown-unknown/debug.
        if child.name not in ("incremental", "build", "deps", ".rustc_info.json"):
            for grandchild in sorted(child.iterdir()):
                maybe_add(grandchild)

    return candidates


def sweep_profile(
    profile_dir: Path,
    now: float,
    keep_incremental: int,
    keep_build: int,
    incremental_age_secs: float,
    build_age_secs: float,
    dry_run: bool,
) -> tuple[int, int, int, int]:
    """Sweep one profile directory and return (inc_dirs, inc_bytes, build_dirs, build_bytes)."""
    inc_dirs = inc_bytes = 0
    bld_dirs = bld_bytes = 0

    inc_root = profile_dir / "incremental"
    if inc_root.is_dir() and not inc_root.is_symlink():
        groups: dict[str, list[tuple[float, int, Path]]] = defaultdict(list)
        for entry in inc_root.iterdir():
            if not entry.is_dir() or entry.is_symlink() or "-" not in entry.name:
                continue
            prefix, _suffix = entry.name.rsplit("-", 1)
            newest, size = measure_tree(entry)
            groups[prefix].append((newest, size, entry))

        for entries in groups.values():
            entries.sort(key=lambda item: item[0], reverse=True)
            for idx, (newest, size, entry) in enumerate(entries):
                if idx >= keep_incremental and (now - newest) >= incremental_age_secs:
                    inc_dirs += 1
                    inc_bytes += size
                    if not dry_run:
                        shutil.rmtree(entry, ignore_errors=True)

    bld_root = profile_dir / "build"
    if bld_root.is_dir() and not bld_root.is_symlink():
        for pkg_dir in bld_root.iterdir():
            if not pkg_dir.is_dir() or pkg_dir.is_symlink():
                continue
            hash_entries: list[tuple[float, int, Path]] = []
            for hdir in pkg_dir.iterdir():
                if not hdir.is_dir() or hdir.is_symlink() or not is_cargo_hash_dir(hdir.name):
                    continue
                newest, size = measure_tree(hdir)
                hash_entries.append((newest, size, hdir))

            hash_entries.sort(key=lambda item: item[0], reverse=True)
            for idx, (newest, size, hdir) in enumerate(hash_entries):
                if idx >= keep_build and (now - newest) >= build_age_secs:
                    bld_dirs += 1
                    bld_bytes += size
                    if not dry_run:
                        shutil.rmtree(hdir, ignore_errors=True)

    return inc_dirs, inc_bytes, bld_dirs, bld_bytes


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description="Prune stale Cargo incremental and build-dir-v2 hash caches."
    )
    parser.add_argument(
        "--target-dir",
        type=Path,
        default=Path(os.environ.get("CARGO_TARGET_DIR", "target")),
        help="Cargo target directory to sweep (default: $CARGO_TARGET_DIR or ./target).",
    )
    parser.add_argument(
        "--dry-run",
        action="store_true",
        help="Show reclaimable directories and bytes without deleting anything.",
    )
    parser.add_argument(
        "--aggressive",
        action="store_true",
        help="Keep only the newest 1 incremental and 1 build hash per package with no age grace window.",
    )
    parser.add_argument(
        "--keep-incremental",
        type=int,
        default=1,
        help="Newest incremental hash directories to retain per crate (default: 1).",
    )
    parser.add_argument(
        "--keep-build",
        type=int,
        default=2,
        help="Newest build-dir hash directories to retain per package (default: 2).",
    )
    parser.add_argument(
        "--incremental-age-hours",
        type=float,
        default=6.0,
        help="Minimum age in hours before older incremental hashes are pruned (default: 6).",
    )
    parser.add_argument(
        "--build-age-hours",
        type=float,
        default=24.0,
        help="Minimum age in hours before older build hashes are pruned (default: 24).",
    )
    return parser.parse_args()


def main() -> int:
    args = parse_args()
    target_dir: Path = args.target_dir
    if not target_dir.is_dir():
        print(f"No target directory found at {target_dir}")
        return 0

    keep_inc = 1 if args.aggressive else max(1, args.keep_incremental)
    keep_bld = 1 if args.aggressive else max(1, args.keep_build)
    inc_age = 0.0 if args.aggressive else max(0.0, args.incremental_age_hours) * 3600.0
    bld_age = 0.0 if args.aggressive else max(0.0, args.build_age_hours) * 3600.0

    now = time.time()
    profiles = discover_profile_dirs(target_dir)
    if not profiles:
        print(f"No Cargo profile caches found under {target_dir}")
        return 0

    total_inc_dirs = total_inc_bytes = 0
    total_bld_dirs = total_bld_bytes = 0
    action = "Would prune" if args.dry_run else "Pruned"

    for profile in profiles:
        inc_d, inc_b, bld_d, bld_b = sweep_profile(
            profile,
            now=now,
            keep_incremental=keep_inc,
            keep_build=keep_bld,
            incremental_age_secs=inc_age,
            build_age_secs=bld_age,
            dry_run=args.dry_run,
        )
        total_inc_dirs += inc_d
        total_inc_bytes += inc_b
        total_bld_dirs += bld_d
        total_bld_bytes += bld_b
        if inc_d or bld_d:
            rel = profile.relative_to(target_dir)
            print(
                f"  {rel}: incremental {inc_d} dirs ({format_bytes(inc_b)}), "
                f"build {bld_d} dirs ({format_bytes(bld_b)})"
            )

    total_bytes = total_inc_bytes + total_bld_bytes
    total_dirs = total_inc_dirs + total_bld_dirs
    if total_dirs == 0:
        print(f"Target cache is already clean ({target_dir}).")
    else:
        print(
            f"{action} {total_dirs} stale hash dirs ({format_bytes(total_bytes)}) "
            f"under {target_dir}."
        )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
