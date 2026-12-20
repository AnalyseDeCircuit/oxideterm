#!/usr/bin/env python3
"""Verify OxideTerm's standalone GPUI patches, XIM resolution and licenses."""

from __future__ import annotations

import argparse
import hashlib
import json
import subprocess
import tarfile
import tomllib
from pathlib import Path


ROOT_DIR = Path(__file__).resolve().parents[2]
GPUI_VENDOR_DIR = ROOT_DIR / "crates" / "gpui"
BASELINE_PATH = GPUI_VENDOR_DIR / "gpui" / "UPSTREAM_BASELINE.toml"
CANONICAL_LICENSE = ROOT_DIR / "licenses/third-party/GPUI-LICENSE-APACHE"
HISTORICAL_CE_LICENSE = GPUI_VENDOR_DIR / "gpui/GPUI_CE_ROOT_LICENSE.md"
PATCH_LEDGER = GPUI_VENDOR_DIR / "gpui/OXIDETERM_PATCHES.md"
UPSTREAM_DIFF = GPUI_VENDOR_DIR / "gpui/UPSTREAM_DIFF.md"
MICROSOFT_TERMINAL_LICENSE = (
    ROOT_DIR / "licenses/third-party/MICROSOFT-TERMINAL-LICENSE-MIT"
)
MICROSOFT_TERMINAL_LICENSE_SHA256 = (
    "3c181bf8ce0bab0c2e5be1b10132d2fa9450a99d3280ffc7136bd4e27a696e98"
)


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--registry-archives",
        type=Path,
        help="Verify the source inventory against eight pristine <package-name>.crate archives.",
    )
    parser.add_argument(
        "--gpui-ce-checkout",
        type=Path,
        help="Optional GPUI-CE Git checkout for the retained historical license.",
    )
    return parser.parse_args()


def load_toml(path: Path) -> dict:
    with path.open("rb") as source:
        return tomllib.load(source)


def verify_package(manifest: dict, entry: dict, baseline: dict) -> None:
    package = manifest["package"]
    if (
        package["name"] != entry["name"]
        or package["version"] != baseline["gpui_version"]
    ):
        raise RuntimeError(f"package name/version differs from baseline: {entry['name']}")
    if package.get("license") != "Apache-2.0":
        raise RuntimeError(f"unexpected GPUI package license: {entry['name']}")
    if package["repository"] != baseline["zed_repository"]:
        raise RuntimeError(f"unexpected GPUI repository: {entry['name']}")
    if manifest["lib"]["name"] != entry["name"]:
        raise RuntimeError(f"unexpected GPUI library name: {entry['name']}")


def upstream_file_bytes(checkout: Path, revision: str, source_path: str) -> bytes:
    return subprocess.check_output(
        ["git", "show", f"{revision}:{source_path}"], cwd=checkout
    )


def normalized_markdown_lines(content: bytes) -> list[bytes]:
    return [line.rstrip(b" \t") for line in content.splitlines()]


def package_delta(
    archive: tarfile.TarFile, prefix: str, directory: Path
) -> dict[str, str]:
    # Only compare regular files. Never use archive names to open local paths.
    def included(path: str) -> bool:
        return not path.startswith("examples/") and path not in {
            ".cargo_vcs_info.json", "Cargo.lock", "Cargo.toml.orig",
            HISTORICAL_CE_LICENSE.name, PATCH_LEDGER.name, UPSTREAM_DIFF.name, BASELINE_PATH.name,
        }

    local = {
        path.relative_to(directory).as_posix(): path
        for path in directory.rglob("*")
        if path.is_file() and not path.is_symlink()
        and included(path.relative_to(directory).as_posix())
    }
    changes = {}
    for member in archive:
        if not member.isfile() or not member.name.startswith(prefix + "/"):
            continue
        name = member.name.removeprefix(prefix + "/")
        if not included(name):
            continue
        path = local.pop(name, None)
        if path is None:
            changes[name] = "Omitted"
        else:
            source = archive.extractfile(member)
            if source is None:
                raise RuntimeError(f"unreadable archive member: {member.name}")
            if source.read() != path.read_bytes():
                changes[name] = "Changed"
    changes.update(dict.fromkeys(local, "Added"))
    return {f"{directory.name}/{name}": kind for name, kind in changes.items()}


def verify_inventory(actual: dict[str, str]) -> None:
    recorded = {}
    for line in UPSTREAM_DIFF.read_text(encoding="utf-8").splitlines():
        if not line.startswith("| `"):
            continue
        _, path, kind, _ = line.split("|", 3)
        path = path.strip().strip("`")
        if path in recorded:
            raise RuntimeError(f"duplicate GPUI inventory entry: {path}")
        recorded[path] = kind.strip()
    if recorded != actual:
        gaps = sorted(actual.items() - recorded.items())
        stale = sorted(recorded.items() - actual.items())
        raise RuntimeError(f"update {UPSTREAM_DIFF.name}: missing {gaps}; stale {stale}")


def main() -> None:
    args = parse_args()
    baseline = load_toml(BASELINE_PATH)
    for key, path in (
        ("historical_gpui_ce_root_license", HISTORICAL_CE_LICENSE),
        ("packaged_license", CANONICAL_LICENSE),
        ("local_patch_ledger", PATCH_LEDGER),
        ("upstream_diff", UPSTREAM_DIFF),
    ):
        if baseline[key] != path.relative_to(ROOT_DIR).as_posix() or not path.is_file():
            raise RuntimeError(f"invalid GPUI baseline path: {key}")
    crates = baseline["crates"]
    names = {entry["name"] for entry in crates}
    paths = {entry["local_path"] for entry in crates}
    if len(crates) != 8 or len(names) != 8 or len(paths) != 8:
        raise RuntimeError("baseline must describe eight distinct local GPUI patch packages")
    workspace = load_toml(ROOT_DIR / "Cargo.toml")
    missing = paths - set(workspace["workspace"]["members"])
    if missing:
        raise RuntimeError(f"GPUI patch crates missing from workspace: {sorted(missing)}")
    patches = {
        name: value
        for name, value in workspace["patch"]["crates-io"].items()
        if name == "gpui" or name.startswith(("gpui_", "gpui-"))
    }
    expected_patches = {entry["name"]: {"path": entry["local_path"]} for entry in crates}
    if patches != expected_patches:
        raise RuntimeError("root crates.io patches differ from the eight recorded GPUI paths")

    canonical_license = CANONICAL_LICENSE.read_bytes()
    microsoft_license_digest = hashlib.sha256(
        MICROSOFT_TERMINAL_LICENSE.read_bytes()
    ).hexdigest()
    if microsoft_license_digest != MICROSOFT_TERMINAL_LICENSE_SHA256:
        raise RuntimeError("Microsoft Terminal license differs from recorded source text")
    locked = load_toml(ROOT_DIR / "Cargo.lock")["package"]
    by_name = {}
    for package in locked:
        name = package["name"]
        by_name.setdefault(name, []).append(package)
        if name.startswith("gpui-pre"):
            raise RuntimeError(f"old GPUI snapshot in Cargo.lock: {name}")
        if name == "gpui" or name.startswith(("gpui_", "gpui-")):
            if package["version"] != baseline["gpui_version"]:
                raise RuntimeError(f"mixed GPUI release in Cargo.lock: {name} {package['version']}")
    # The Linux DMA-BUF bridge downcasts the renderer's device and queue by type.
    if [p["version"] for p in by_name.get("wgpu", [])] != [baseline["wgpu_version"]]:
        raise RuntimeError("WGPU renderer and video import must resolve one WGPU version")
    for name, directory, owner in (
        ("zed-xim", "zed-xim", "gpui_platform_linux"),
        ("zed-xim-ctext", "xim-ctext", "zed-xim"),
        ("zed-xim-parser", "xim-parser", "zed-xim"),
    ):
        expected_path = (GPUI_VENDOR_DIR / directory).relative_to(ROOT_DIR).as_posix()
        packages = by_name.get(name, [])
        owners = by_name.get(owner, [])
        if (
            workspace["patch"]["crates-io"].get(name) != {"path": expected_path}
            or len(packages) != 1
            or "source" in packages[0]
            or len(owners) != 1
            or name not in owners[0].get("dependencies", [])
        ):
            raise RuntimeError(f"{owner} must use OxideTerm's patched {name}")
    changes = {}
    for entry in crates:
        directory = ROOT_DIR / entry["local_path"]
        verify_package(load_toml(directory / "Cargo.toml"), entry, baseline)
        if (directory / "LICENSE-APACHE").read_bytes() != canonical_license:
            raise RuntimeError(f"GPUI patch license differs from canonical copy: {directory}")
        packages = [package for package in locked if package["name"] == entry["name"]]
        if (
            len(packages) != 1
            or packages[0]["version"] != baseline["gpui_version"]
            or "source" in packages[0]
        ):
            raise RuntimeError(f"Cargo.lock does not resolve the recorded local patch: {entry['name']}")
        if args.registry_archives is not None:
            archive_path = args.registry_archives / f"{entry['name']}.crate"
            archive_digest = hashlib.sha256(archive_path.read_bytes()).hexdigest()
            if archive_digest != entry["registry_checksum"]:
                raise RuntimeError(f"registry archive checksum differs from baseline: {archive_path}")
            prefix = f"{entry['name']}-{baseline['gpui_version']}"
            with tarfile.open(archive_path, "r:gz") as archive:
                # Read members directly; verification never extracts untrusted archive paths.
                manifest_file = archive.extractfile(f"{prefix}/Cargo.toml")
                license_file = archive.extractfile(f"{prefix}/LICENSE-APACHE")
                vcs_file = archive.extractfile(f"{prefix}/.cargo_vcs_info.json")
                if manifest_file is None or license_file is None or vcs_file is None:
                    raise RuntimeError(f"missing registry manifest/license/VCS info: {archive_path}")
                vcs = json.load(vcs_file)
                if (vcs["git"]["sha1"] != baseline["zed_commit"]
                        or vcs["git"].get("dirty")
                        or vcs["path_in_vcs"] != entry["path_in_vcs"]):
                    raise RuntimeError(f"unexpected upstream revision or path: {archive_path}")
                verify_package(
                    tomllib.loads(manifest_file.read().decode("utf-8")), entry, baseline
                )
                if license_file.read() != canonical_license:
                    raise RuntimeError(f"registry license differs from canonical copy: {archive_path}")
                changes.update(package_delta(archive, prefix, directory))

    if args.registry_archives is not None:
        verify_inventory(changes)
        print(f"verified {len(changes)} GPUI file differences against the registry archives")
    if args.gpui_ce_checkout is not None:
        revision = baseline["gpui_ce_commit"]
        if canonical_license != upstream_file_bytes(
            args.gpui_ce_checkout, revision, "crates/gpui/LICENSE-APACHE"
        ):
            raise RuntimeError("canonical GPUI license differs from historical GPUI-CE")
        if normalized_markdown_lines(
            HISTORICAL_CE_LICENSE.read_bytes()
        ) != normalized_markdown_lines(
            upstream_file_bytes(args.gpui_ce_checkout, revision, "LICENSE.md")
        ):
            raise RuntimeError("retained GPUI-CE root license differs from historical source")
    print(
        f"verified eight GPUI {baseline['gpui_version']} local patches, WGPU and XIM "
        f"with Zed source metadata {baseline['zed_commit']}"
    )


if __name__ == "__main__":
    main()
