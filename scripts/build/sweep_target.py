#!/usr/bin/env python3
"""Fast Cargo target cache sweeper aligned with cargo-sweep workflows and Cargo 1.100+.

Supports Cargo's ``build-dir-layout-v2`` (``<profile>/build/<pkg>/<hash>``),
``incremental/<crate>-<hash>``, and legacy ``.fingerprint``/``deps`` leftovers.
Uses ``os.scandir`` with O(1) timestamp probes and a bounded thread pool so
scanning and deletion stay fast on large workspaces.
"""

from __future__ import annotations

import argparse
from collections import defaultdict
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass
import os
from pathlib import Path
import re
import shutil
import time

DEFAULT_STAMP_FILE = ".sweep.timestamp"
SIZE_UNITS: dict[str, int] = {
    "b": 1,
    "k": 1000,
    "kb": 1000,
    "ki": 1024,
    "kib": 1024,
    "m": 1000**2,
    "mb": 1000**2,
    "mi": 1024**2,
    "mib": 1024**2,
    "g": 1000**3,
    "gb": 1000**3,
    "gi": 1024**3,
    "gib": 1024**3,
    "t": 1000**4,
    "tb": 1000**4,
    "ti": 1024**4,
    "tib": 1024**4,
}


@dataclass(slots=True)
class CacheUnit:
    profile: Path
    kind: str  # "incremental" | "build"
    group: str
    path: Path
    mtime: float
    size: int = -1


def format_bytes(num_bytes: int) -> str:
    value = float(num_bytes)
    for unit in ("B", "KiB", "MiB", "GiB", "TiB"):
        if value < 1024.0 or unit == "TiB":
            return f"{value:.2f} {unit}" if unit != "B" else f"{int(value)} B"
        value /= 1024.0
    return f"{num_bytes} B"


def parse_size(raw: str) -> int:
    match = re.fullmatch(r"\s*([0-9]+(?:\.[0-9]+)?)\s*([a-zA-Z]*)\s*", raw)
    if not match:
        raise argparse.ArgumentTypeError(
            f"invalid size {raw!r}; expected values like 10GiB, 15GB, 500MiB"
        )
    amount = float(match.group(1))
    unit = (match.group(2) or "gib").lower()
    multiplier = SIZE_UNITS.get(unit)
    if multiplier is None:
        raise argparse.ArgumentTypeError(f"unsupported size unit {match.group(2)!r}")
    return int(amount * multiplier)


def is_cargo_hash_dir(name: str) -> bool:
    return len(name) >= 8 and all(ch in "0123456789abcdef" for ch in name)


def fast_dir_size(path: Path) -> int:
    """Recursively sum file sizes using os.scandir without following symlinks."""
    total = 0
    stack = [os.fspath(path)]
    while stack:
        current = stack.pop()
        try:
            with os.scandir(current) as it:
                for entry in it:
                    try:
                        if entry.is_dir(follow_symlinks=False):
                            stack.append(entry.path)
                        else:
                            total += entry.stat(follow_symlinks=False).st_size
                    except OSError:
                        continue
        except OSError:
            continue
    return total


def fast_build_unit_mtime(unit_dir: Path) -> float:
    """Probe Cargo build-v2 unit last-used time in O(1) syscalls."""
    fp_dir = os.path.join(unit_dir, "fingerprint")
    invoked = os.path.join(fp_dir, "invoked.timestamp")
    try:
        st = os.lstat(invoked)
        return max(st.st_mtime, st.st_atime)
    except OSError:
        pass

    newest = 0.0
    for probe in (fp_dir, os.fspath(unit_dir)):
        try:
            st = os.lstat(probe)
            if st.st_mtime > newest:
                newest = st.st_mtime
        except OSError:
            continue
    try:
        with os.scandir(fp_dir) as it:
            for entry in it:
                try:
                    mt = entry.stat(follow_symlinks=False).st_mtime
                    if mt > newest:
                        newest = mt
                except OSError:
                    continue
    except OSError:
        pass
    return newest


def fast_incremental_unit_mtime(unit_dir: Path) -> float:
    """Probe incremental session dir last-used time in a single shallow scandir."""
    try:
        newest = os.lstat(unit_dir).st_mtime
    except OSError:
        return 0.0
    try:
        with os.scandir(unit_dir) as it:
            for entry in it:
                try:
                    st = entry.stat(follow_symlinks=False)
                    if st.st_mtime > newest:
                        newest = st.st_mtime
                except OSError:
                    continue
    except OSError:
        pass
    return newest


def discover_target_dirs(roots: list[Path], recursive: bool) -> list[Path]:
    """Resolve Cargo target directories from explicit paths or recursive workspace search."""
    found: list[Path] = []
    seen: set[Path] = set()

    def add_target(candidate: Path) -> None:
        resolved = candidate.resolve()
        if resolved not in seen and resolved.is_dir():
            seen.add(resolved)
            found.append(resolved)

    for root in roots:
        if not root.exists():
            continue
        if not recursive:
            if (root / "Cargo.toml").is_file() and (root / "target").is_dir():
                add_target(root / "target")
            else:
                add_target(root)
            continue

        # Recursive search for Cargo projects containing a target/ directory.
        stack = [os.fspath(root)]
        while stack:
            current = stack.pop()
            try:
                with os.scandir(current) as it:
                    entries = list(it)
            except OSError:
                continue
            has_manifest = any(
                e.name == "Cargo.toml" and e.is_file(follow_symlinks=False) for e in entries
            )
            for entry in entries:
                if not entry.is_dir(follow_symlinks=False):
                    continue
                name = entry.name
                if name == "target" and has_manifest:
                    add_target(Path(entry.path))
                    continue
                if name in (".git", "node_modules", "target", ".venv", "dist"):
                    continue
                stack.append(entry.path)

    return found


def discover_profile_dirs(target_dir: Path) -> list[Path]:
    """Find profile directories containing Cargo ``incremental/`` or ``build/``."""
    if not target_dir.is_dir():
        return []
    profiles: list[Path] = []
    seen: set[Path] = set()

    def maybe_add(profile_dir: Path) -> None:
        if profile_dir in seen or not profile_dir.is_dir() or profile_dir.is_symlink():
            return
        if (profile_dir / "incremental").is_dir() or (profile_dir / "build").is_dir():
            seen.add(profile_dir)
            profiles.append(profile_dir)

    try:
        with os.scandir(target_dir) as it:
            children = sorted((Path(e.path) for e in it if e.is_dir(follow_symlinks=False)))
    except OSError:
        return []

    for child in children:
        maybe_add(child)
        if child.name not in ("incremental", "build", "deps", "tmp"):
            try:
                with os.scandir(child) as it:
                    for grandchild in sorted(
                        (Path(e.path) for e in it if e.is_dir(follow_symlinks=False))
                    ):
                        maybe_add(grandchild)
            except OSError:
                continue

    return profiles


def collect_profile_units(profile_dir: Path, executor: ThreadPoolExecutor) -> list[CacheUnit]:
    """Collect all incremental and build-v2 hash units under one profile directory."""
    raw_inc: list[tuple[str, Path]] = []
    inc_root = profile_dir / "incremental"
    if inc_root.is_dir() and not inc_root.is_symlink():
        try:
            with os.scandir(inc_root) as it:
                for entry in it:
                    if not entry.is_dir(follow_symlinks=False) or "-" not in entry.name:
                        continue
                    prefix, _suffix = entry.name.rsplit("-", 1)
                    raw_inc.append((prefix, Path(entry.path)))
        except OSError:
            pass

    raw_bld: list[tuple[str, Path]] = []
    bld_root = profile_dir / "build"
    if bld_root.is_dir() and not bld_root.is_symlink():
        try:
            with os.scandir(bld_root) as pkg_it:
                for pkg_entry in pkg_it:
                    if not pkg_entry.is_dir(follow_symlinks=False):
                        continue
                    pkg_name = pkg_entry.name
                    try:
                        with os.scandir(pkg_entry.path) as hash_it:
                            for h_entry in hash_it:
                                if h_entry.is_dir(follow_symlinks=False) and is_cargo_hash_dir(
                                    h_entry.name
                                ):
                                    raw_bld.append((pkg_name, Path(h_entry.path)))
                    except OSError:
                        continue
        except OSError:
            pass

    inc_mtimes = list(executor.map(lambda item: fast_incremental_unit_mtime(item[1]), raw_inc))
    bld_mtimes = list(executor.map(lambda item: fast_build_unit_mtime(item[1]), raw_bld))

    units: list[CacheUnit] = []
    for (group, path), mt in zip(raw_inc, inc_mtimes):
        units.append(CacheUnit(profile_dir, "incremental", group, path, mt))
    for (group, path), mt in zip(raw_bld, bld_mtimes):
        units.append(CacheUnit(profile_dir, "build", group, path, mt))
    return units


def select_stale_units(
    units: list[CacheUnit],
    cutoff_ts: float | None,
    inc_cutoff_ts: float | None,
    keep_incremental: int,
    keep_build: int,
    strict: bool,
) -> tuple[list[CacheUnit], list[CacheUnit]]:
    """Partition units into (to_delete, kept) using per-package ranking and cutoff age."""
    # Check whether the entire profile is dormant relative to an explicit cutoff.
    profile_newest = max((u.mtime for u in units), default=0.0)
    profile_dormant = (
        strict or (cutoff_ts is not None and profile_newest < cutoff_ts and keep_build == 0)
    )

    by_group: dict[tuple[str, str], list[CacheUnit]] = defaultdict(list)
    for unit in units:
        by_group[(unit.kind, unit.group)].append(unit)

    to_delete: list[CacheUnit] = []
    kept: list[CacheUnit] = []

    for (kind, _group), group_units in by_group.items():
        group_units.sort(key=lambda u: u.mtime, reverse=True)
        keep_n = 0 if profile_dormant else (keep_incremental if kind == "incremental" else keep_build)
        age_cutoff = inc_cutoff_ts if kind == "incremental" else cutoff_ts

        for idx, unit in enumerate(group_units):
            if idx < keep_n:
                kept.append(unit)
                continue
            if age_cutoff is None or unit.mtime < age_cutoff:
                to_delete.append(unit)
            else:
                kept.append(unit)

    return to_delete, kept


def measure_non_unit_bytes(target_dir: Path, unit_paths: set[str]) -> int:
    """Measure bytes under target_dir excluding already-sized hash unit directories."""
    total = 0
    stack = [os.fspath(target_dir)]
    while stack:
        current = stack.pop()
        if current in unit_paths:
            continue
        try:
            with os.scandir(current) as it:
                for entry in it:
                    try:
                        if entry.is_dir(follow_symlinks=False):
                            if entry.path not in unit_paths:
                                stack.append(entry.path)
                        else:
                            total += entry.stat(follow_symlinks=False).st_size
                    except OSError:
                        continue
        except OSError:
            continue
    return total


def select_for_maxsize(
    all_units: list[CacheUnit],
    target_dir: Path,
    max_bytes: int,
    keep_incremental: int,
    keep_build: int,
    strict: bool,
    executor: ThreadPoolExecutor,
) -> list[CacheUnit]:
    """Pick oldest prunable units first until target_dir fits under max_bytes."""
    sizes = list(executor.map(lambda u: fast_dir_size(u.path), all_units))
    for unit, sz in zip(all_units, sizes):
        unit.size = sz

    unit_path_set = {os.fspath(u.path) for u in all_units}
    total_target_bytes = sum(u.size for u in all_units) + measure_non_unit_bytes(
        target_dir, unit_path_set
    )
    if total_target_bytes <= max_bytes:
        return []

    need_to_free = total_target_bytes - max_bytes

    # Rank per (profile, kind, group) so duplicate older hashes are evicted before active slots.
    by_group: dict[tuple[Path, str, str], list[CacheUnit]] = defaultdict(list)
    for unit in all_units:
        by_group[(unit.profile, unit.kind, unit.group)].append(unit)

    tier1_duplicates: list[CacheUnit] = []
    tier2_active: list[CacheUnit] = []
    for (_profile, kind, _group), group_units in by_group.items():
        group_units.sort(key=lambda u: u.mtime, reverse=True)
        keep_n = 0 if strict else (keep_incremental if kind == "incremental" else keep_build)
        for idx, unit in enumerate(group_units):
            if idx >= keep_n:
                tier1_duplicates.append(unit)
            else:
                tier2_active.append(unit)

    tier1_duplicates.sort(key=lambda u: u.mtime)
    tier2_active.sort(key=lambda u: u.mtime)

    selected: list[CacheUnit] = []
    freed = 0
    for pool in (tier1_duplicates, tier2_active):
        for unit in pool:
            if freed >= need_to_free:
                return selected
            selected.append(unit)
            freed += unit.size
    return selected


def remove_dir(path: Path) -> bool:
    try:
        shutil.rmtree(path, ignore_errors=False)
        return True
    except OSError:
        shutil.rmtree(path, ignore_errors=True)
        return not path.exists()


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        prog="just sweep",
        description="Fast Cargo target cache cleaner aligned with cargo-sweep + Cargo 1.100 build-dir-v2.",
    )
    parser.add_argument(
        "paths",
        nargs="*",
        type=Path,
        help="Optional project or target directories to sweep (default: $CARGO_TARGET_DIR or ./target).",
    )
    parser.add_argument(
        "--target-dir",
        type=Path,
        default=None,
        help="Explicit Cargo target directory to sweep.",
    )
    parser.add_argument(
        "-t",
        "--time",
        type=float,
        default=None,
        metavar="DAYS",
        help="Remove cached hash directories untouched for at least DAYS days (supports decimals like 0.5).",
    )
    parser.add_argument(
        "--maxsize",
        type=parse_size,
        default=None,
        metavar="SIZE",
        help="Keep target directory under SIZE (e.g. 10GiB, 15GB, 500MiB) by pruning oldest hashes first.",
    )
    parser.add_argument(
        "-s",
        "--stamp",
        action="store_true",
        help=f"Write a timestamp marker ({DEFAULT_STAMP_FILE}) for a subsequent --file sweep.",
    )
    parser.add_argument(
        "-f",
        "--file",
        action="store_true",
        help=f"Remove artifacts older than the timestamp marker ({DEFAULT_STAMP_FILE}).",
    )
    parser.add_argument(
        "--stamp-file",
        type=Path,
        default=Path(DEFAULT_STAMP_FILE),
        help=f"Custom path for --stamp / --file marker (default: {DEFAULT_STAMP_FILE}).",
    )
    parser.add_argument(
        "-r",
        "--recursive",
        action="store_true",
        help="Recursively scan paths for Cargo projects containing target/ directories.",
    )
    parser.add_argument(
        "-d",
        "--dry-run",
        action="store_true",
        help="Preview reclaimable directories and bytes without deleting anything.",
    )
    parser.add_argument(
        "-v",
        "--verbose",
        action="store_true",
        help="Print every pruned directory path.",
    )
    parser.add_argument(
        "--aggressive",
        action="store_true",
        help="Keep only the newest 1 incremental and 1 build hash per package with no age grace window.",
    )
    parser.add_argument(
        "--strict",
        action="store_true",
        help="Allow --time / --file to prune even the last remaining hash of dormant packages.",
    )
    parser.add_argument(
        "--keep-incremental",
        type=int,
        default=None,
        help="Newest incremental hash directories to retain per crate (default: 1).",
    )
    parser.add_argument(
        "--keep-build",
        type=int,
        default=None,
        help="Newest build-dir hash directories to retain per package (default: 2, or 1 with --time/--aggressive).",
    )
    parser.add_argument(
        "-j",
        "--jobs",
        type=int,
        default=min(16, (os.cpu_count() or 4) * 2),
        help="Concurrent filesystem worker threads (default: auto).",
    )
    return parser.parse_args()


def main() -> int:
    started = time.perf_counter()
    args = parse_args()

    if args.stamp:
        args.stamp_file.write_text(f"{time.time():.6f}\n", encoding="utf-8")
        print(f"Wrote sweep timestamp marker to {args.stamp_file}")
        return 0

    roots: list[Path] = []
    if args.target_dir is not None:
        roots.append(args.target_dir)
    if args.paths:
        roots.extend(args.paths)
    if not roots:
        roots.append(Path(os.environ.get("CARGO_TARGET_DIR", "target")))

    target_dirs = discover_target_dirs(roots, recursive=args.recursive)
    if not target_dirs:
        print("No Cargo target directories found.")
        return 0

    now = time.time()
    cutoff_ts: float | None = None
    inc_cutoff_ts: float | None = None

    if args.file:
        if not args.stamp_file.is_file():
            print(f"Stamp file not found: {args.stamp_file} (run `just sweep --stamp` first)")
            return 1
        try:
            cutoff_ts = float(args.stamp_file.read_text(encoding="utf-8").strip())
        except ValueError:
            cutoff_ts = args.stamp_file.stat().st_mtime
        inc_cutoff_ts = cutoff_ts
    elif args.time is not None:
        age_secs = max(0.0, args.time) * 86400.0
        cutoff_ts = now - age_secs
        inc_cutoff_ts = cutoff_ts
    elif args.aggressive:
        cutoff_ts = None
        inc_cutoff_ts = None
    elif args.maxsize is None:
        # Default safe mode: prune older duplicate hashes while keeping recent builds hot.
        inc_cutoff_ts = now - 6.0 * 3600.0
        cutoff_ts = now - 24.0 * 3600.0

    default_keep_inc = 1
    default_keep_bld = 1 if (args.aggressive or args.time is not None or args.file) else 2
    keep_inc = max(0, default_keep_inc if args.keep_incremental is None else args.keep_incremental)
    keep_bld = max(0, default_keep_bld if args.keep_build is None else args.keep_build)

    workers = max(1, args.jobs)
    action = "Would prune" if args.dry_run else "Pruned"
    grand_dirs = 0
    grand_bytes = 0

    with ThreadPoolExecutor(max_workers=workers) as executor:
        for target_dir in target_dirs:
            profiles = discover_profile_dirs(target_dir)
            if not profiles:
                continue

            all_units: list[CacheUnit] = []
            for profile in profiles:
                all_units.extend(collect_profile_units(profile, executor))

            if args.maxsize is not None:
                selected = select_for_maxsize(
                    all_units,
                    target_dir=target_dir,
                    max_bytes=args.maxsize,
                    keep_incremental=keep_inc,
                    keep_build=keep_bld,
                    strict=args.strict,
                    executor=executor,
                )
            else:
                selected = []
                units_by_profile: dict[Path, list[CacheUnit]] = defaultdict(list)
                for unit in all_units:
                    units_by_profile[unit.profile].append(unit)
                for profile in profiles:
                    profile_units = units_by_profile.get(profile, [])
                    if not profile_units:
                        continue
                    to_delete, _kept = select_stale_units(
                        profile_units,
                        cutoff_ts=cutoff_ts,
                        inc_cutoff_ts=inc_cutoff_ts,
                        keep_incremental=keep_inc,
                        keep_build=keep_bld,
                        strict=args.strict,
                    )
                    selected.extend(to_delete)

            # Compute exact sizes only for directories actually selected for pruning.
            unsized = [u for u in selected if u.size < 0]
            if unsized:
                for unit, sz in zip(unsized, executor.map(lambda u: fast_dir_size(u.path), unsized)):
                    unit.size = sz

            if not args.dry_run and selected:
                list(executor.map(lambda u: remove_dir(u.path), selected))

            per_profile: dict[Path, list[int]] = defaultdict(lambda: [0, 0, 0, 0])
            for unit in selected:
                stats = per_profile[unit.profile]
                if unit.kind == "incremental":
                    stats[0] += 1
                    stats[1] += max(0, unit.size)
                else:
                    stats[2] += 1
                    stats[3] += max(0, unit.size)
                if args.verbose:
                    print(f"  [{unit.kind}] {unit.path} ({format_bytes(max(0, unit.size))})")

            for profile in profiles:
                if profile not in per_profile:
                    continue
                inc_d, inc_b, bld_d, bld_b = per_profile[profile]
                rel = profile.relative_to(target_dir)
                print(
                    f"  {rel}: incremental {inc_d} dirs ({format_bytes(inc_b)}), "
                    f"build {bld_d} dirs ({format_bytes(bld_b)})"
                )

            grand_dirs += len(selected)
            grand_bytes += sum(max(0, u.size) for u in selected)

    elapsed = time.perf_counter() - started
    if grand_dirs == 0:
        print(f"Target cache is already clean ({elapsed:.2f}s).")
    else:
        print(f"{action} {grand_dirs} stale hash dirs ({format_bytes(grand_bytes)}) in {elapsed:.2f}s.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
