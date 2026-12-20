#!/usr/bin/env python3
"""Prune Cargo caches without building the workspace or running cargo metadata.

Hold Cargo's profile locks from discovery through removal. Modification times
are age hints, not proof that an artifact is unused. Retention wins over size.
"""

from __future__ import annotations

import argparse
from collections import defaultdict
from concurrent.futures import ThreadPoolExecutor
from contextlib import ExitStack, contextmanager
from dataclasses import dataclass, field
import json
import math
import os
from pathlib import Path
import re
import shutil
import stat
import sys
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


# A v1 unit can own a fingerprint, build-script directory and multiple deps files.
# Never remove an unpaired deps file based solely on its age.
HASH = re.compile(r"[0-9a-f]{16}")
INCREMENTAL = re.compile(r"(.+)-[a-z0-9]{8,16}")
LEGACY_ARTIFACT = re.compile(
    r"[\w.-]+-([0-9a-f]{16})(?:\.(?:d|rlib|rmeta|so|dylib|dll|dll\.lib|dll\.exp|exe|pdb|a|lib|wasm|dSYM))?"
)
LOCKS = (".cargo-build-lock", ".cargo-lock", ".cargo-artifact-lock")


@dataclass(slots=True)
class CacheUnit:
    profile: Path
    kind: str
    group: str
    path: Path
    extras: tuple[Path, ...] = ()
    mtime: float = 0
    size: int = 0

    @property
    def paths(self) -> tuple[Path, ...]:
        return (self.path, *self.extras)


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
    if not math.isfinite(amount * multiplier):
        raise argparse.ArgumentTypeError("size is too large")
    return int(amount * multiplier)


def real_dir(path: Path) -> bool:
    try:
        st = path.lstat()
    except FileNotFoundError:
        return False
    return stat.S_ISDIR(st.st_mode) and not is_reparse_point(st)


def is_reparse_point(st: os.stat_result) -> bool:
    # Windows junctions, unlike ordinary symlinks, may report themselves as directories.
    return bool(getattr(st, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT)


def subdirs(path: Path):
    with os.scandir(path) as entries:
        for entry in entries:
            if entry.is_dir(follow_symlinks=False) and (
                os.name != "nt" or not is_reparse_point(entry.stat(follow_symlinks=False))
            ):
                yield Path(entry.path)


def discover_target_dirs(roots: list[Path], recursive: bool) -> list[Path]:
    found: dict[Path, None] = {}
    for root in roots:
        if not root.is_dir():
            continue
        if not recursive:
            candidate = root / "target" if (root / "Cargo.toml").is_file() else root
            if candidate.is_dir():
                found[candidate.resolve()] = None
            continue
        stack = [root]
        while stack:
            current = stack.pop()
            if current.name == "target":
                found[current.resolve()] = None
                continue
            for child in subdirs(current):
                if child.name == "target":
                    if (current / "Cargo.toml").is_file():
                        found[child.resolve()] = None
                elif child.name not in (".git", "node_modules", ".venv", "dist"):
                    stack.append(child)
    return list(found)


def discover_profile_dirs(root: Path) -> list[Path]:
    def is_profile(path: Path) -> bool:
        return any(real_dir(path / name) for name in ("incremental", "build", ".fingerprint"))

    profiles = []
    for child in subdirs(root):
        if is_profile(child):
            profiles.append(child)
        elif child.name not in ("doc", "package", "tmp", "incremental", "deps", "build"):
            profiles.extend(p for p in subdirs(child) if is_profile(p))
    return sorted(profiles)


@contextmanager
def lock_profile(profile: Path):
    # Match Cargo's build/artifact lock order. Closing all descriptors releases
    # the locks even when a second lock is busy. Never create a lock in a dry run.
    with ExitStack() as stack:
        found = False
        for name in LOCKS:
            path = profile / name
            try:
                st = path.lstat()
            except FileNotFoundError:
                continue
            if not stat.S_ISREG(st.st_mode) or is_reparse_point(st):
                raise OSError(f"unsafe Cargo lock: {path}")
            fd = os.open(path, os.O_RDWR | getattr(os, "O_NOFOLLOW", 0))
            stack.callback(os.close, fd)
            if os.name == "nt":
                import msvcrt

                msvcrt.locking(fd, msvcrt.LK_NBLCK, 1)
            else:
                import fcntl

                fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
            if not os.path.samestat(os.fstat(fd), path.lstat()):
                raise OSError(f"Cargo lock replaced: {path}")
            if name != ".cargo-artifact-lock":
                found = True
        if not found:
            raise OSError("no Cargo build lock; not a recognized local Cargo profile")
        yield


def legacy_units(profile: Path):
    fingerprints = profile / ".fingerprint"
    if not real_dir(fingerprints):
        return
    by_hash: dict[str, list[Path]] = defaultdict(list)
    for fp in subdirs(fingerprints):
        name, sep, digest = fp.name.rpartition("-")
        if name and sep and HASH.fullmatch(digest):
            by_hash[digest].append(fp)

    artifacts: dict[str, list[Path]] = defaultdict(list)
    deps = profile / "deps"
    if by_hash and real_dir(deps):
        with os.scandir(deps) as entries:
            for entry in entries:
                match = LEGACY_ARTIFACT.fullmatch(entry.name)
                if match and match[1] in by_hash and not entry.is_symlink():
                    artifacts[match[1]].append(Path(entry.path))
    build = profile / "build"
    has_build = real_dir(build)
    for digest, paths in by_hash.items():
        if len(paths) != 1:
            continue
        fp = paths[0]
        extras = artifacts[digest]
        if has_build and real_dir(build / fp.name):
            extras.append(build / fp.name)
        yield CacheUnit(profile, "legacy", fp.name.rsplit("-", 1)[0], fp, tuple(extras))


def profile_units(profile: Path):
    inc = profile / "incremental"
    if real_dir(inc):
        for path in subdirs(inc):
            match = INCREMENTAL.fullmatch(path.name)
            if match:
                yield CacheUnit(profile, "incremental", match[1], path)
    build = profile / "build"
    if real_dir(build):
        for package in subdirs(build):
            for path in subdirs(package):
                if HASH.fullmatch(path.name) and real_dir(path / "fingerprint"):
                    yield CacheUnit(profile, "build", package.name, path)
    yield from legacy_units(profile)


def modified(path: Path) -> float:
    st = path.lstat()
    stamp = st.st_mtime
    if stat.S_ISDIR(st.st_mode) and not is_reparse_point(st):
        with os.scandir(path) as entries:
            for entry in entries:
                stamp = max(stamp, entry.stat(follow_symlinks=False).st_mtime)
    return stamp


def inspect_unit(unit: CacheUnit, protect_variants: bool) -> tuple:
    if unit.kind == "incremental":
        unit.mtime = modified(unit.path)
        return ()
    fp = unit.path / "fingerprint" if unit.kind == "build" else unit.path
    unit.mtime = max(fp.lstat().st_mtime, unit.path.lstat().st_mtime)
    if unit.kind == "build":
        run = unit.path / "run"
        if real_dir(run):
            unit.mtime = max(unit.mtime, modified(run))
    for path in unit.extras:
        unit.mtime = max(unit.mtime, modified(path))
    variants = []
    with os.scandir(fp) as entries:
        for entry in entries:
            st = entry.stat(follow_symlinks=False)
            unit.mtime = max(unit.mtime, st.st_mtime)
            if entry.name == "invoked.timestamp":
                unit.mtime = max(unit.mtime, st.st_atime)
            if not protect_variants or not entry.name.endswith(".json"):
                continue
            if not stat.S_ISREG(st.st_mode) or is_reparse_point(st):
                return (unit.path,)
            try:
                with open(entry.path, "rb") as data:
                    meta = json.load(data)
            except (ValueError, RecursionError):
                # An unreadable build variant must not displace a known-good one.
                return (unit.path,)
            if not isinstance(meta, dict) or "profile" not in meta:
                return (unit.path,)
            # Check, build, tests and different feature sets can all be warm
            # for the same package. Cargo's unit hash alone can't tell us this.
            variants.append((entry.name, str(meta["profile"]), str(meta.get("features"))))
    return tuple(sorted(variants))


def installed_versions() -> set[bytes]:
    # Read rustup's local manifests instead of starting rustc, updating channels
    # or guessing Cargo's private compiler fingerprint from a directory name.
    home = Path(os.environ.get("RUSTUP_HOME", Path.home() / ".rustup"))
    versions = set()
    for toolchain in (home / "toolchains").iterdir():
        if not toolchain.is_dir():
            continue
        manifest = toolchain / "lib/rustlib/multirust-channel-manifest.toml"
        match = re.search(
            rb'(?m)^\[pkg\.rustc\]\s+version\s*=\s*"([^"]+)"', manifest.read_bytes()
        )
        if not match:
            raise ValueError(f"cannot identify installed rustc for {toolchain.name}")
        versions.add(match[1])
    if not versions:
        raise ValueError("no rustup toolchains identified")
    return versions


def obsolete_compiler(unit: CacheUnit, installed: set[bytes]) -> bool:
    # Metadata embeds the compiler version near the beginning. Unrecognized
    # formats, mixed artifacts and build scripts without metadata are retained.
    if unit.kind == "build":
        out = unit.path / "out"
        if not real_dir(out):
            return False
        candidates = out.glob("*.rmeta")
    else:
        candidates = (p for p in unit.extras if p.suffix == ".rmeta")
    found = False
    for path in candidates:
        st = path.lstat()
        if not stat.S_ISREG(st.st_mode) or is_reparse_point(st):
            return False
        with path.open("rb") as stream:
            header = stream.read(192)
        version = re.search(rb"rustc ([\d.]+(?:-nightly|-beta(?:\.\d+)?)? \([0-9a-f]+ [\d-]+\))", header)
        if not header.startswith(b"rust\x00") or not version or version[1] in installed:
            return False
        found = True
    return found


def select_group(
    group: list[CacheUnit],
    keep: int,
    cutoff: float | None,
    installed: set[bytes] | None,
) -> list[CacheUnit]:
    # Directory mtime is a lower bound on the timestamp used below. A fully
    # recent group needs neither incremental-session walks nor JSON parsing.
    if cutoff is not None and all(u.path.lstat().st_mtime >= cutoff for u in group):
        return []
    variants: dict[tuple, list[CacheUnit]] = defaultdict(list)
    for unit in group:
        key = inspect_unit(unit, protect_variants=keep > 0)
        variants[key].append(unit)

    selected = []
    for units in variants.values():
        units.sort(key=lambda unit: unit.mtime, reverse=True)
        for unit in units[keep:]:
            if cutoff is not None and unit.mtime >= cutoff:
                continue
            if installed is not None and not obsolete_compiler(unit, installed):
                continue
            selected.append(unit)
    return selected


def select_stale_units(profiles, args, cutoff, inc_cutoff, installed, pool):
    # Most groups have just one unit. Don't stat every fingerprint and
    # incremental session or submit one future per cache directory.
    def groups():
        for profile in profiles:
            grouped = defaultdict(list)
            for unit in profile_units(profile):
                grouped[unit.kind, unit.group].append(unit)
            for (kind, _), group in grouped.items():
                incremental = kind == "incremental"
                if installed is not None and incremental:
                    continue
                keep = args.keep_incremental if incremental else args.keep_build
                if len(group) > keep:
                    yield group, keep, inc_cutoff if incremental else cutoff

    def inspect(item):
        group, keep, age = item
        return select_group(group, keep, age, installed)

    selected = [unit for batch in pool.map(inspect, groups()) for unit in batch]
    selected.sort(key=lambda unit: (unit.mtime, unit.path))
    return selected


@dataclass(slots=True)
class Usage:
    size: int = 0
    links: list[os.stat_result] = field(default_factory=list)

    def add(self, st: os.stat_result) -> None:
        if st.st_nlink > 1 and stat.S_ISREG(st.st_mode):
            self.links.append(st)
        else:
            self.size += allocated(st)


def allocated(st: os.stat_result) -> int:
    return st.st_blocks * 512 if hasattr(st, "st_blocks") else st.st_size


def measure(paths, exclude=None) -> Usage:
    usage = Usage()
    stack = []
    for path in paths:
        st = path.lstat()
        if stat.S_ISDIR(st.st_mode) and not is_reparse_point(st):
            stack.append(path)
        else:
            usage.add(st)
    while stack:
        with os.scandir(stack.pop()) as entries:
            for entry in entries:
                if exclude and entry.path in exclude:
                    continue
                st = entry.stat(follow_symlinks=False)
                if stat.S_ISDIR(st.st_mode) and not is_reparse_point(st):
                    stack.append(entry.path)
                else:
                    usage.add(st)
    return usage


def measure_units(root: Path, units: list[CacheUnit], need_total: bool, pool):
    # Count each inode once in the total. Its blocks become reclaimable only
    # with the last link, including links outside the selected directories.
    seen = defaultdict(int)
    total = 0
    if need_total:
        skip = {os.fspath(p) for unit in units for p in unit.paths}
        rest = pool.submit(measure, [root], skip)
    for unit, usage in zip(units, pool.map(lambda u: measure(u.paths), units)):
        unit.size = usage.size
        total += usage.size
        for st in usage.links:
            key = (st.st_dev, st.st_ino)
            if not seen[key]:
                total += allocated(st)
            seen[key] += 1
            if seen[key] == st.st_nlink:
                unit.size += allocated(st)
    if need_total:
        usage = rest.result()
        total += usage.size
        for st in usage.links:
            key = (st.st_dev, st.st_ino)
            if key not in seen:
                total += allocated(st)
                seen[key] = 1
    return total


def remove_unit(unit: CacheUnit) -> str | None:
    try:
        # Invalidate the fingerprint first so a partial legacy cleanup can't
        # leave Cargo treating an incomplete set of artifacts as fresh.
        for path in unit.paths:
            if real_dir(path):
                shutil.rmtree(path)
            else:
                path.unlink()
    except OSError as exc:
        return str(exc)
    return None


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        prog="just sweep",
        description="Remove old Cargo units, preserving recent builds and per-variant minimums.",
        epilog="Default: keep two per group and exclude incremental data newer than 6h and builds newer than 24h. "
        "Age is an estimate, not Cargo's dependency graph. Use --dry-run -v first.",
    )
    parser.add_argument("paths", nargs="*", type=Path, help="Cargo project or cache roots.")
    parser.add_argument("--target-dir", type=Path, help="Explicit Cargo cache root.")
    age = parser.add_mutually_exclusive_group()
    age.add_argument("-t", "--time", type=float, metavar="DAYS", help="Filter by age in days.")
    age.add_argument("-f", "--file", action="store_true", help="Filter by stamp time.")
    age.add_argument("-s", "--stamp", action="store_true", help="Only create the time marker.")
    age.add_argument("--aggressive", action="store_true",
                     help="No age window; keep the newest unit per group by default.")
    parser.add_argument("--stamp-file", type=Path, default=Path(DEFAULT_STAMP_FILE),
                        help=f"Marker for --stamp / --file (default: {DEFAULT_STAMP_FILE}).")
    parser.add_argument("--maxsize", type=parse_size, metavar="SIZE",
                        help="Best-effort target size, e.g. 10GiB. Never overrides retention. "
                        "Use --time or --file to also require a minimum age.")
    parser.add_argument("--installed", action="store_true",
                        help="Only prune .rmeta units from versions absent from local rustup "
                        "manifests. Unknown versions are kept. No implicit minimum.")
    parser.add_argument("--strict", action="store_true",
                        help="With --time or --file, drop implicit minimums (not explicit ones).")
    parser.add_argument("--keep-incremental", type=int, metavar="N",
                        help="Minimum incremental directories to keep per crate and profile.")
    parser.add_argument("--keep-build", type=int, metavar="N",
                        help="Minimum build units to keep per package, profile and variant.")
    parser.add_argument("-r", "--recursive", action="store_true", help="Find nested Cargo projects.")
    parser.add_argument("-d", "--dry-run", action="store_true", help="Preview without changing files.")
    parser.add_argument("-v", "--verbose", action="store_true", help="Show each affected path.")
    parser.add_argument("-j", "--jobs", type=int, default=min(16, (os.cpu_count() or 4) * 2),
                        help="Concurrent filesystem workers (default: auto).")
    args = parser.parse_args()
    if args.jobs < 1:
        parser.error("--jobs must be positive")
    if args.time is not None and (not math.isfinite(args.time) or args.time < 0):
        parser.error("--time must be finite and non-negative")
    if args.strict and args.time is None and not args.file:
        parser.error("--strict requires --time or --file")
    if args.stamp and (args.maxsize is not None or args.installed):
        parser.error("--stamp cannot be combined with a cleanup operation")
    default_keep = 0 if args.strict or args.installed else (1 if args.aggressive else 2)
    for option in ("keep_incremental", "keep_build"):
        if getattr(args, option) is None:
            setattr(args, option, default_keep)
        elif getattr(args, option) < 0:
            parser.error("--keep counts cannot be negative")
    return args


def cutoffs(args):
    now = time.time()
    if args.file:
        raw = args.stamp_file.read_text(encoding="utf-8").strip()
        stamp = float(raw) if raw else args.stamp_file.stat().st_mtime
        if not math.isfinite(stamp) or stamp <= 0 or stamp > now:
            raise ValueError("invalid or future sweep timestamp")
        return stamp, stamp
    if args.time is not None:
        stamp = now - args.time * 86400
        return stamp, stamp
    if args.aggressive or args.installed or args.maxsize is not None:
        return None, None
    return now - 24 * 3600, now - 6 * 3600


def sweep_root(root, args, cutoff, inc_cutoff, installed, pool) -> bool:
    with ExitStack() as locks:
        profiles = discover_profile_dirs(root)
        if not profiles:
            print(f"{root}: no Cargo profiles found.")
            return True
        for profile in profiles:
            try:
                locks.enter_context(lock_profile(profile))
            except OSError as exc:
                print(f"Skipping {root}: profile busy or unsafe ({profile}): {exc}", file=sys.stderr)
                return False

        units = select_stale_units(profiles, args, cutoff, inc_cutoff, installed, pool)
        total = measure_units(root, units, args.maxsize is not None, pool)
        limit_met = True
        if args.maxsize is not None:
            remaining = total
            count = 0
            for unit in units:
                if remaining <= args.maxsize:
                    break
                remaining -= unit.size
                count += 1
            units = units[:count]
            limit_met = remaining <= args.maxsize
            if not limit_met:
                print(f"{root}: retained or unmanaged data exceeds --maxsize by "
                      f"{format_bytes(remaining - args.maxsize)}.", file=sys.stderr)

        if not units:
            print(f"{root}: no eligible cache units.")
            return limit_met

        failed = 0
        removed = []
        if args.dry_run:
            removed = units
        else:
            before = shutil.disk_usage(root).free
            for unit, error in zip(units, pool.map(remove_unit, units)):
                if error:
                    print(f"Failed to remove {unit.path}: {error}", file=sys.stderr)
                    failed += 1
                else:
                    removed.append(unit)
            delta = shutil.disk_usage(root).free - before

        counts = defaultdict(int)
        for unit in removed:
            counts[unit.profile, unit.kind] += 1
            if args.verbose:
                for path in unit.paths:
                    print(f"  [{unit.kind}] {path}")
        for (profile, kind), count in sorted(counts.items()):
            print(f"  {profile.relative_to(root)}: {kind} {count} units")
        action = "Would prune" if args.dry_run else "Pruned"
        summary = f"{action} {len(removed)} cache units in {root}"
        if not failed:
            summary += f" (estimated reclaimable: {format_bytes(sum(u.size for u in removed))})"
        else:
            summary += f" ({failed} failed)"
        print(summary)
        if not args.dry_run:
            print(f"Filesystem free-space change: {'+' if delta >= 0 else '-'}{format_bytes(abs(delta))}")
        return not failed and limit_met


def main() -> int:
    args = parse_args()
    started = time.perf_counter()
    try:
        if args.stamp:
            if args.dry_run:
                print(f"Would write sweep timestamp marker to {args.stamp_file}")
            else:
                args.stamp_file.write_text(f"{time.time():.6f}\n", encoding="utf-8")
                print(f"Wrote sweep timestamp marker to {args.stamp_file}")
            return 0
        cutoff, inc_cutoff = cutoffs(args)
        installed = installed_versions() if args.installed else None
        roots = ([args.target_dir] if args.target_dir else []) + args.paths
        if not roots:
            default = (os.environ.get("CARGO_BUILD_BUILD_DIR") or os.environ.get("CARGO_TARGET_DIR")
                       or os.environ.get("CARGO_BUILD_TARGET_DIR") or "target")
            roots = [Path("." if args.recursive else default)]
        targets = discover_target_dirs(roots, args.recursive)
        if not targets:
            print("No Cargo target directories found.")
            return 0
        success = True
        with ThreadPoolExecutor(max_workers=args.jobs) as pool:
            for target in targets:
                if not sweep_root(target, args, cutoff, inc_cutoff, installed, pool):
                    success = False
        print(f"Sweep finished in {time.perf_counter() - started:.2f}s.")
        return 0 if success else 1
    except (OSError, ValueError) as exc:
        print(f"Sweep failed: {exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
