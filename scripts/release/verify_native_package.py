#!/usr/bin/env python3
"""Verify native release artifacts before they are uploaded."""

from __future__ import annotations

import argparse
import json
import plistlib
import re
import shutil
import subprocess
import tarfile
import tempfile
import zipfile
from pathlib import Path

from conpty_runtime import runtime_files as conpty_runtime_files, verify_digest
from package_native import (
    APP_BIN,
    BASE_APP_NAME,
    CLI_BIN,
    UPDATE_HELPER_BIN,
    UPDATE_HELPER_DIR,
    host_triple,
    linux_gnu_multiarch_triplet,
    macos_binary_paths,
    macos_bundle_version_fields,
    macos_signing_identity,
    verify_macos_app_signature,
    verify_macos_signature,
    windows_numeric_version,
)


REQUIRED_DOCUMENTS = {
    "ALACRITTY-LICENSE-APACHE",
    "GPUI-LICENSE-APACHE",
    "LICENSE",
    "MICROSOFT-TERMINAL-LICENSE-MIT",
    "SUPPAFTP-LICENSE-MIT",
    "VTE-LICENSE-APACHE",
    "VTE-LICENSE-MIT",
    "VT100-LICENSE-MIT",
    "NOTICE",
    "DISTRO-ICONS-NOTICE.md",
    "SERVICE-ICONS-NOTICE.md",
    "CC-BY-SA-3.0.txt",
    "CC-BY-SA-4.0.txt",
    "CC-BY-SA-2.5.txt",
    "CC-BY-3.0.txt",
    "CC-BY-4.0.txt",
    "MATERIAL-ICON-THEME-LICENSE-MIT",
    "THIRD_PARTY_NOTICES.md",
}
LINUX_DEB_GRAPHICS_RECOMMENDS = {"libegl1", "libvulkan1"}
LINUX_RPM_GRAPHICS_RECOMMENDS = {"libglvnd-egl", "vulkan-loader"}
LINUX_DEB_MEDIA_RECOMMENDS = {
    "gstreamer1.0-plugins-base",
    "gstreamer1.0-plugins-good",
    "gstreamer1.0-plugins-bad",
    "gstreamer1.0-libav",
    "gstreamer1.0-x",
    "gstreamer1.0-pulseaudio",
}
LINUX_RPM_MEDIA_RECOMMENDS = {
    "gstreamer1-plugins-base",
    "gstreamer1-plugins-good",
    "gstreamer1-plugins-bad-free",
    "gstreamer1-plugin-openh264",
    "openh264",
}
LINUX_GLIBC_MAX_VERSION = (2, 31)
LINUX_GLIBC_MAX_VERSIONS = {
    "x86_64-unknown-linux-gnu": (2, 31),
    "aarch64-unknown-linux-gnu": (2, 31),
    # Upstream glibc introduced LoongArch64 New World in 2.36; Deepin 25
    # (crimson) cross-builds target glibc 2.38 so both Deepin 25 and newer
    # Debian/Ubuntu/New World distributions are supported.
    "loongarch64-unknown-linux-gnu": (2, 38),
    # Debian 13 (trixie) cross-builds target official riscv64 releases.
    "riscv64gc-unknown-linux-gnu": (2, 41),
}
MACOS_MIN_SDK_VERSION = (26, 0, 0)
MACOS_MAX_DEPLOYMENT_TARGET = (13, 0, 0)
PACKAGE_VERSION_FILENAME = "VERSION"
PORTABLE_PLUGINS_DIR = "data/plugins"
PORTABLE_UPDATE_MANIFEST_FILENAME = "portable-update.json"
PORTABLE_UPDATE_MANIFEST_FORMAT = 1


def normalized_version(raw: str) -> str:
    """Match the package script's tag-to-artifact version normalization."""
    for prefix in ("refs/tags/", "native-v", "gpui-v", "v"):
        if raw.startswith(prefix):
            raw = raw[len(prefix) :]
    return raw


def target_label(target: str) -> str:
    labels = {
        "x86_64-apple-darwin": "macos_x64",
        "aarch64-apple-darwin": "macos_arm64",
        "x86_64-pc-windows-msvc": "windows_x64",
        "aarch64-pc-windows-msvc": "windows_arm64",
        "x86_64-unknown-linux-gnu": "linux_x64",
        "aarch64-unknown-linux-gnu": "linux_arm64",
        "loongarch64-unknown-linux-gnu": "linux_loong64",
        "riscv64gc-unknown-linux-gnu": "linux_riscv64",
    }
    if target not in labels:
        raise ValueError(f"unsupported release target: {target}")
    return labels[target]


def expected_artifact_names(target: str, version: str) -> set[str]:
    label = target_label(target)
    names = {f"OxideTerm_{version}_{label}_portable"}
    if "windows" in target:
        return {
            f"OxideTerm_{version}_{label}-setup.exe",
            f"OxideTerm_{version}_{label}_portable.zip",
        }
    names = {f"OxideTerm_{version}_{label}_portable.tar.gz"}
    if "apple-darwin" in target:
        names.update(
            {
                f"OxideTerm_{version}_{label}.app.zip",
                f"OxideTerm_{version}_{label}.dmg",
            }
        )
        if "-" not in version:
            names.add(f"OxideTerm_{version}_{label}.app.tar.gz")
    if "linux" in target:
        names.update(
            {
                f"OxideTerm_{version}_{label}.deb",
                f"OxideTerm_{version}_{label}.rpm",
            }
        )
        if target in {"x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu"}:
            names.add(f"OxideTerm_{version}_{label}.AppImage")
    return names


def archive_names(path: Path) -> set[str]:
    if path.suffix == ".zip":
        with zipfile.ZipFile(path) as archive:
            return set(archive.namelist())
    if path.name.endswith(".tar.gz"):
        with tarfile.open(path, "r:gz") as archive:
            return set(archive.getnames())
    raise ValueError(f"unsupported archive: {path}")


def require_archive_suffixes(names: set[str], suffixes: set[str], artifact: Path) -> None:
    normalized_names = {name.rstrip("/") for name in names}
    missing = [
        suffix
        for suffix in suffixes
        if not any(name.endswith(suffix) for name in normalized_names)
    ]
    if missing:
        raise RuntimeError(f"{artifact.name} is missing archive entries: {', '.join(missing)}")


def archive_entry_bytes(path: Path, suffix: str) -> bytes:
    """Read one archive entry selected by a stable package-relative suffix."""
    if path.suffix == ".zip":
        with zipfile.ZipFile(path) as archive:
            matches = [name for name in archive.namelist() if name.endswith(suffix)]
            if len(matches) != 1:
                raise RuntimeError(f"expected one {suffix} in {path.name}, found {len(matches)}")
            return archive.read(matches[0])
    with tarfile.open(path, "r:gz") as archive:
        matches = [member for member in archive.getmembers() if member.name.endswith(suffix)]
        if len(matches) != 1:
            raise RuntimeError(f"expected one {suffix} in {path.name}, found {len(matches)}")
        extracted = archive.extractfile(matches[0])
        if extracted is None:
            raise RuntimeError(f"{suffix} in {path.name} is not a regular file")
        return extracted.read()


def verify_embedded_version(path: Path, suffix: str, expected_version: str) -> None:
    actual = archive_entry_bytes(path, suffix).decode("utf-8").strip()
    if actual != expected_version:
        raise RuntimeError(
            f"{path.name} contains version {actual!r}, expected {expected_version!r}"
        )


def verify_portable_archive(path: Path, target: str, expected_version: str) -> None:
    executable = "oxideterm-native.exe" if "windows" in target else "oxideterm-native"
    update_helper = (
        "tools/oxideterm-update-helper.exe"
        if "windows" in target
        else "tools/oxideterm-update-helper"
    )
    require_archive_suffixes(
        archive_names(path),
        REQUIRED_DOCUMENTS
        | {
            PACKAGE_VERSION_FILENAME,
            PORTABLE_PLUGINS_DIR,
            "portable",
            PORTABLE_UPDATE_MANIFEST_FILENAME,
            update_helper,
            executable,
        },
        path,
    )
    verify_embedded_version(path, PACKAGE_VERSION_FILENAME, expected_version)
    manifest = json.loads(
        archive_entry_bytes(path, PORTABLE_UPDATE_MANIFEST_FILENAME).decode("utf-8")
    )
    if manifest.get("formatVersion") != PORTABLE_UPDATE_MANIFEST_FORMAT:
        raise RuntimeError(f"{path.name} has an unsupported portable update manifest")
    if manifest.get("appExecutable") != executable:
        raise RuntimeError(f"{path.name} portable update manifest has the wrong executable")
    if manifest.get("updateHelper") != update_helper:
        raise RuntimeError(f"{path.name} portable update manifest has the wrong helper")
    managed_entries = manifest.get("managedEntries")
    required_managed_entries = {
        executable,
        "resources",
        "tools",
        "portable",
        PACKAGE_VERSION_FILENAME,
        PORTABLE_UPDATE_MANIFEST_FILENAME,
    }
    if not isinstance(managed_entries, list) or not required_managed_entries.issubset(
        managed_entries
    ):
        raise RuntimeError(f"{path.name} portable update manifest is incomplete")
    if {"data", "portable.json"} & set(managed_entries):
        raise RuntimeError(f"{path.name} portable update manifest includes user data")
    if "windows" in target:
        for name, (_, digest) in conpty_runtime_files(target).items():
            entry = f"/resources/conpty/{name}"
            verify_digest(archive_entry_bytes(path, entry), digest, entry)


def verify_macos_app_archive(
    path: Path, expected_version: str, *, signed: bool, notarized: bool
) -> None:
    suffixes = {
        ".app/Contents/MacOS/oxideterm-native",
        f".app/Contents/Resources/licenses/{PACKAGE_VERSION_FILENAME}",
        *(f".app/Contents/Resources/licenses/{name}" for name in REQUIRED_DOCUMENTS),
    }
    require_archive_suffixes(archive_names(path), suffixes, path)
    verify_embedded_version(path, PACKAGE_VERSION_FILENAME, expected_version)
    plist = plistlib.loads(archive_entry_bytes(path, ".app/Contents/Info.plist"))
    for key, expected in macos_bundle_version_fields(expected_version).items():
        actual = plist.get(key)
        if actual != expected:
            raise RuntimeError(
                f"{path.name} Info.plist contains {key}={actual!r}, expected {expected!r}"
            )
    if signed:
        verify_macos_archived_app_signature(path, notarized=notarized)


def verify_macos_archived_app_signature(path: Path, *, notarized: bool) -> None:
    with tempfile.TemporaryDirectory() as directory:
        if path.suffix == ".zip":
            run_checked(["ditto", "-x", "-k", str(path), directory])
        else:
            with tarfile.open(path, "r:gz") as archive:
                archive.extractall(directory, filter="data")
        bundles = [
            bundle for bundle in Path(directory).glob("*.app")
            if bundle.is_dir() and not bundle.is_symlink()
        ]
        if len(bundles) != 1:
            raise RuntimeError(f"expected one .app in {path.name}, found {len(bundles)}")
        app = bundles[0]
        verify_macos_app_signature(app)
        if notarized:
            run_checked(["xcrun", "stapler", "validate", str(app)])


def run_checked(command: list[str], *, cwd: Path | None = None) -> str:
    result = subprocess.run(
        command,
        cwd=cwd,
        text=True,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        check=False,
    )
    if result.returncode != 0:
        raise RuntimeError(f"command failed ({result.returncode}): {' '.join(command)}\n{result.stdout}")
    return result.stdout


def verify_binary_architecture(path: Path, target: str) -> None:
    file_tool = shutil.which("file")
    if not file_tool:
        raise RuntimeError("file is required for release architecture verification")
    description = run_checked([file_tool, str(path)]).lower()
    if target.startswith("x86_64"):
        expected = ("x86-64", "x86_64")
    elif target.startswith("aarch64"):
        expected = ("arm64", "aarch64")
    elif target.startswith("loongarch64"):
        expected = ("loongarch",)
    elif target.startswith("riscv64"):
        expected = ("risc-v", "riscv")
    else:
        raise RuntimeError(f"unsupported architecture verification target: {target}")
    if not any(marker in description for marker in expected):
        raise RuntimeError(f"{path.name} does not match {target}: {description.strip()}")


def verify_macos_build_version(binary: Path) -> None:
    """Require modern AppKit styling without raising the supported macOS baseline."""
    output = run_checked(["xcrun", "vtool", "-show-build", str(binary)])
    versions = re.findall(
        r"platform MACOS\s+minos (\d+\.\d+(?:\.\d+)?)\s+sdk (\d+\.\d+(?:\.\d+)?)",
        output,
    )
    if not versions:
        raise RuntimeError(f"{binary.name} does not declare a macOS build version")
    for minimum, sdk in versions:
        minimum_version = tuple(map(int, minimum.split(".")))
        sdk_version = tuple(map(int, sdk.split(".")))
        if sdk_version + (0,) * (3 - len(sdk_version)) < MACOS_MIN_SDK_VERSION:
            raise RuntimeError(
                f"{binary.name} was linked with macOS SDK {sdk}; SDK 26.0 or newer "
                "is required for native macOS 26 controls"
            )
        if minimum_version + (0,) * (3 - len(minimum_version)) > MACOS_MAX_DEPLOYMENT_TARGET:
            raise RuntimeError(
                f"{binary.name} requires macOS {minimum}, exceeding the supported 13.0 baseline"
            )


def extract_portable_binary(path: Path, target: str, destination: Path) -> Path:
    if path.suffix == ".zip":
        with zipfile.ZipFile(path) as archive:
            archive.extractall(destination)
    else:
        with tarfile.open(path, "r:gz") as archive:
            archive.extractall(destination, filter="data")
    executable = "oxideterm-native.exe" if "windows" in target else "oxideterm-native"
    matches = list(destination.rglob(executable))
    if len(matches) != 1:
        raise RuntimeError(f"expected one {executable} in {path.name}, found {len(matches)}")
    return matches[0]


def parse_elf_needed_libraries(dynamic_section: str) -> list[str]:
    """Extract DT_NEEDED shared library filenames from `readelf -d` output."""
    return re.findall(r"\(NEEDED\)\s+Shared library:\s+\[([^\]]+)\]", dynamic_section)


def linux_portable_binary_paths(package_root: Path, target: str) -> list[Path]:
    """Collect every shipped Linux ELF executable under a portable package root."""
    binaries = [package_root / "oxideterm-native"]
    for candidate in (
        package_root / "resources" / "cli-bin" / target / "oxideterm",
        package_root / "tools" / "oxideterm-update-helper",
    ):
        if candidate.is_file():
            binaries.append(candidate)
    return binaries


def verify_linux_dynamic_libraries(binary: Path, target: str | None = None) -> None:
    if target and target != host_triple():
        readelf = shutil.which("readelf")
        if not readelf:
            raise RuntimeError("readelf is required for cross-target Linux library verification")
        needed = parse_elf_needed_libraries(run_checked([readelf, "-d", str(binary)]))
        if not needed:
            raise RuntimeError(f"{binary.name} does not declare any DT_NEEDED shared libraries")
        triplet = linux_gnu_multiarch_triplet(target)
        target_dirs = [
            Path("/usr/lib") / triplet,
            Path("/lib") / triplet,
            Path("/usr") / triplet / "lib",
        ]
        # Architecture-qualified dynamic loaders (for example
        # ld-linux-loongarch-lp64d.so.1) live under /lib64 even on multiarch
        # hosts; keep regular shared libraries scoped strictly to target dirs
        # so host /lib64 libraries cannot mask missing cross libraries.
        loader_dirs = [*target_dirs, Path("/lib64"), Path("/usr/lib64")]
        missing = [
            library
            for library in needed
            if not any(
                (directory / library).exists()
                for directory in (loader_dirs if library.startswith("ld-linux-") else target_dirs)
            )
        ]
        if missing:
            raise RuntimeError(
                f"Cross-compiled Linux binary has unresolved libraries in {triplet}: {', '.join(missing)}"
            )
        return

    ldd = shutil.which("ldd")
    if not ldd:
        raise RuntimeError("ldd is required for Linux release verification")
    output = run_checked([ldd, str(binary)])
    missing = [line.strip() for line in output.splitlines() if "not found" in line]
    if missing:
        raise RuntimeError(f"Linux binary has unresolved libraries: {'; '.join(missing)}")
    # WGPU loads Vulkan and EGL with dlopen, so ldd cannot prove that either
    # graphics path is installed. Package metadata and VM smoke tests cover it.


def parse_glibc_versions(version_info: str) -> set[tuple[int, int]]:
    """Collect the glibc symbol versions required by an ELF binary."""
    return {
        (int(major), int(minor))
        for major, minor in re.findall(r"GLIBC_(\d+)\.(\d+)", version_info)
    }


def verify_linux_glibc_compatibility(binary: Path, target: str | None = None) -> None:
    """Reject release binaries that exceed the supported glibc baseline."""
    readelf = shutil.which("readelf")
    if not readelf:
        raise RuntimeError(
            "readelf is required for Linux glibc compatibility verification"
        )
    versions = parse_glibc_versions(
        run_checked([readelf, "--version-info", str(binary)])
    )
    if not versions:
        raise RuntimeError(f"{binary.name} does not declare any glibc symbol versions")
    required_version = max(versions)
    max_version = (
        LINUX_GLIBC_MAX_VERSIONS.get(target, LINUX_GLIBC_MAX_VERSION)
        if target
        else LINUX_GLIBC_MAX_VERSION
    )
    if required_version > max_version:
        required = ".".join(str(component) for component in required_version)
        supported = ".".join(str(component) for component in max_version)
        raise RuntimeError(
            f"{binary.name} requires glibc {required}, "
            f"exceeding the supported {supported} baseline"
        )


def require_metadata_values(
    metadata: str,
    expected_values: set[str],
    artifact: Path,
    field_name: str,
) -> None:
    """Require semantic package names in one metadata field."""
    metadata_values = set(re.findall(r"[A-Za-z0-9][A-Za-z0-9+.-]*", metadata))
    missing = sorted(expected_values - metadata_values)
    if missing:
        raise RuntimeError(
            f"{artifact.name} {field_name} is missing: {', '.join(missing)}"
        )


def verify_deb(path: Path, expected_version: str) -> None:
    dpkg_deb = shutil.which("dpkg-deb")
    if not dpkg_deb:
        raise RuntimeError("dpkg-deb is required for Debian package verification")
    listing = run_checked([dpkg_deb, "--contents", str(path)])
    for name in REQUIRED_DOCUMENTS:
        if name not in listing:
            raise RuntimeError(f"{path.name} does not contain {name}")
    info = run_checked([dpkg_deb, "--field", str(path), "Depends"])
    if not info.strip():
        raise RuntimeError(f"{path.name} has an empty Depends field")
    for forbidden in sorted(LINUX_DEB_MEDIA_RECOMMENDS):
        if forbidden in re.findall(r"[A-Za-z0-9][A-Za-z0-9+.-]*", info):
            raise RuntimeError(
                f"{path.name} Depends field must not hard-require optional media plugin {forbidden}"
            )
    recommendations = run_checked([dpkg_deb, "--field", str(path), "Recommends"])
    require_metadata_values(
        recommendations,
        LINUX_DEB_GRAPHICS_RECOMMENDS | LINUX_DEB_MEDIA_RECOMMENDS,
        path,
        "Recommends field",
    )
    actual_version = run_checked([dpkg_deb, "--field", str(path), "Version"]).strip()
    debian_version = expected_version.replace("-", "~")
    if actual_version != debian_version:
        raise RuntimeError(
            f"{path.name} contains Debian version {actual_version!r}, expected {debian_version!r}"
        )


def verify_rpm(path: Path, target: str, expected_version: str) -> None:
    rpm = shutil.which("rpm")
    if not rpm:
        raise RuntimeError("rpm is required for RPM package verification")
    listing = run_checked([rpm, "-qpl", str(path)])
    for name in REQUIRED_DOCUMENTS | {PACKAGE_VERSION_FILENAME, "PACKAGE_KIND"}:
        if name not in listing:
            raise RuntimeError(f"{path.name} does not contain {name}")
    requirements = run_checked([rpm, "-qpR", str(path)])
    requirement_lines = requirements.splitlines()
    if not any(".so" in requirement for requirement in requirement_lines):
        raise RuntimeError(f"{path.name} has no shared-library runtime requirements")
    for forbidden in sorted(LINUX_RPM_MEDIA_RECOMMENDS):
        if forbidden in requirement_lines:
            raise RuntimeError(
                f"{path.name} Requires must not hard-require optional media package {forbidden}"
            )
    recommendations = run_checked([rpm, "-qp", "--recommends", str(path)])
    require_metadata_values(
        recommendations,
        LINUX_RPM_GRAPHICS_RECOMMENDS | LINUX_RPM_MEDIA_RECOMMENDS,
        path,
        "recommended packages",
    )
    actual_version = run_checked([rpm, "-qp", "--qf", "%{VERSION}-%{RELEASE}", str(path)]).strip()
    if "-" in expected_version:
        upstream, prerelease = expected_version.split("-", 1)
        normalized = "".join(character if character.isalnum() else "." for character in prerelease).strip(".")
        expected_rpm_version = f"{upstream}-0.{normalized or 'preview'}"
    else:
        expected_rpm_version = f"{expected_version}-1"
    if actual_version != expected_rpm_version:
        raise RuntimeError(
            f"{path.name} contains RPM version {actual_version!r}, expected {expected_rpm_version!r}"
        )
    rpm_arch_map = {
        "x86_64-unknown-linux-gnu": "x86_64",
        "aarch64-unknown-linux-gnu": "aarch64",
        "loongarch64-unknown-linux-gnu": "loongarch64",
        "riscv64gc-unknown-linux-gnu": "riscv64",
    }
    expected_arch = rpm_arch_map[target]
    actual_arch = run_checked([rpm, "-qp", "--qf", "%{ARCH}", str(path)]).strip()
    if actual_arch != expected_arch:
        raise RuntimeError(f"{path.name} contains RPM arch {actual_arch!r}, expected {expected_arch!r}")


def verify_appimage(path: Path, expected_version: str) -> None:
    path.chmod(path.stat().st_mode | 0o111)
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        run_checked([str(path.resolve()), "--appimage-extract"], cwd=root)
        extracted = root / "squashfs-root"
        for name in REQUIRED_DOCUMENTS:
            if not list(extracted.rglob(name)):
                raise RuntimeError(f"{path.name} does not contain {name}")
        if not list((extracted / "usr" / "lib").glob("libgssapi*.so*")):
            raise RuntimeError(f"{path.name} does not contain the Kerberos GSSAPI runtime")
        for forbidden in ("libstdc++.so*", "libgcc_s.so*", "libvulkan.so*", "libGL*.so*", "libEGL.so*", "libdrm*.so*"):
            bundled = list((extracted / "usr" / "lib").glob(forbidden))
            if bundled:
                raise RuntimeError(
                    f"{path.name} must not bundle host runtime/GPU library {bundled[0].name}"
                )
        versions = list(extracted.rglob(PACKAGE_VERSION_FILENAME))
        if not versions or all(item.read_text(encoding="utf-8").strip() != expected_version for item in versions):
            raise RuntimeError(f"{path.name} does not contain version {expected_version}")


def verify_windows_version_info(path: Path, version: str, seven_zip: str) -> None:
    # Force the PE reader even for NSIS. It reports fixed and string versions
    # under the same key, so converting the output to a dict would lose one.
    lines = run_checked([seven_zip, "l", "-slt", "-tPE", str(path)]).splitlines()
    numeric = windows_numeric_version(version)
    for field in (
        f"ProductName: {BASE_APP_NAME}",
        "CompanyName: AnalyseDeCircuit",
        f"OriginalFilename: {path.name}",
        f"FileVersion: {numeric}",
        f"FileVersion: {version}",
        f"ProductVersion: {numeric}",
        f"ProductVersion: {version}",
    ):
        if field not in lines:
            raise RuntimeError(f"{path.name} is missing Windows version info: {field}")
    for key in ("InternalName", "FileDescription", "LegalCopyright"):
        if not any(line.startswith(f"{key}: ") and line.partition(": ")[2].strip() for line in lines):
            raise RuntimeError(f"{path.name} is missing Windows version info: {key}")


def windows_seven_zip() -> str:
    seven_zip = next((shutil.which(name) for name in ("7z", "7zz", "7za") if shutil.which(name)), None)
    if not seven_zip:
        raise RuntimeError("7-Zip is required for Windows package verification")
    return seven_zip


def verify_windows_payload(root: Path, target: str, version: str, seven_zip: str) -> None:
    for executable in (
        root / f"{APP_BIN}.exe",
        root / UPDATE_HELPER_DIR / f"{UPDATE_HELPER_BIN}.exe",
        root / "resources" / "cli-bin" / target / f"{CLI_BIN}.exe",
    ):
        verify_windows_version_info(executable, version, seven_zip)


def verify_windows_installer(path: Path, expected_version: str, target: str) -> None:
    seven_zip = windows_seven_zip()
    verify_windows_version_info(path, expected_version, seven_zip)
    listing = run_checked([seven_zip, "l", "-slt", str(path)])
    for name in REQUIRED_DOCUMENTS | {
        PACKAGE_VERSION_FILENAME,
        "oxideterm-native.exe",
        "oxideterm-update-helper.exe",
    }:
        if name not in listing:
            raise RuntimeError(f"{path.name} does not contain {name}")
    with tempfile.TemporaryDirectory() as directory:
        run_checked([seven_zip, "x", "-y", f"-o{directory}", str(path)])
        versions = list(Path(directory).rglob(PACKAGE_VERSION_FILENAME))
        if not versions or all(item.read_text(encoding="utf-8").strip() != expected_version for item in versions):
            raise RuntimeError(f"{path.name} does not contain version {expected_version}")

        # NSIS includes separate normal-install and staged-update payloads.
        for root in (Path(directory), Path(directory) / "install"):
            verify_windows_payload(root, target, expected_version, seven_zip)
            for name, (_, digest) in conpty_runtime_files(target).items():
                runtime = root / "resources" / "conpty" / name
                relative = runtime.relative_to(directory).as_posix()
                if not runtime.is_file():
                    raise RuntimeError(f"{path.name} must contain {relative}")
                verify_digest(runtime.read_bytes(), digest, relative)


def verify_release(
    dist: Path, target: str, version: str, *, macos_notarized: bool = False
) -> dict[str, object]:
    version = normalized_version(version)
    macos = "apple-darwin" in target
    macos_signed = macos and (macos_notarized or macos_signing_identity() != "-")
    expected = expected_artifact_names(target, version)
    missing = sorted(name for name in expected if not (dist / name).is_file())
    if missing:
        raise RuntimeError(f"missing release artifacts: {', '.join(missing)}")
    empty = sorted(name for name in expected if (dist / name).stat().st_size == 0)
    if empty:
        raise RuntimeError(f"empty release artifacts: {', '.join(empty)}")

    label = target_label(target)
    portable_name = (
        f"OxideTerm_{version}_{label}_portable.zip"
        if "windows" in target
        else f"OxideTerm_{version}_{label}_portable.tar.gz"
    )
    portable_path = dist / portable_name
    verify_portable_archive(portable_path, target, version)
    with tempfile.TemporaryDirectory() as directory:
        binary = extract_portable_binary(portable_path, target, Path(directory))
        if "linux" in target:
            for linux_binary in linux_portable_binary_paths(binary.parent, target):
                verify_binary_architecture(linux_binary, target)
                verify_linux_dynamic_libraries(linux_binary, target)
                verify_linux_glibc_compatibility(linux_binary, target)
        else:
            verify_binary_architecture(binary, target)
            if "windows" in target:
                verify_windows_payload(binary.parent, target, version, windows_seven_zip())
            if macos:
                verify_macos_build_version(binary)
                if macos_signed:
                    for path in macos_binary_paths(binary.parent):
                        verify_macos_signature(path)

    if "windows" in target:
        verify_windows_installer(dist / f"OxideTerm_{version}_{label}-setup.exe", version, target)
    elif macos:
        app_zip = dist / f"OxideTerm_{version}_{label}.app.zip"
        verify_macos_app_archive(
            app_zip, version, signed=macos_signed, notarized=macos_notarized
        )
        if macos_signed:
            disk_image = dist / f"OxideTerm_{version}_{label}.dmg"
            verify_macos_signature(disk_image)
            if macos_notarized:
                run_checked(["xcrun", "stapler", "validate", str(disk_image)])
        legacy_archive = dist / f"OxideTerm_{version}_{label}.app.tar.gz"
        if legacy_archive.exists():
            verify_macos_app_archive(
                legacy_archive, version, signed=macos_signed, notarized=macos_notarized
            )
    elif "linux" in target:
        if target in {"x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu"}:
            verify_appimage(dist / f"OxideTerm_{version}_{label}.AppImage", version)
        verify_deb(dist / f"OxideTerm_{version}_{label}.deb", version)
        verify_rpm(dist / f"OxideTerm_{version}_{label}.rpm", target, version)

    return {"target": target, "version": version, "artifacts": sorted(expected), "status": "ok"}


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--target", required=True)
    parser.add_argument("--version", required=True)
    parser.add_argument("--dist", type=Path, default=Path("dist"))
    parser.add_argument(
        "--macos-notarized", action="store_true",
        help="Require Developer ID signatures and validate the stapled macOS tickets.",
    )
    args = parser.parse_args()
    try:
        summary = verify_release(
            args.dist, args.target, args.version, macos_notarized=args.macos_notarized
        )
    except Exception as error:
        print(json.dumps({"status": "error", "error": str(error)}, ensure_ascii=True))
        return 1
    print(json.dumps(summary, ensure_ascii=True, sort_keys=True))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
