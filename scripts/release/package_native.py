#!/usr/bin/env python3
"""Build native OxideTerm release artifacts without assuming a Unix shell."""

from __future__ import annotations

import json
import os
import plistlib
import re
import shutil
import stat
import subprocess
import sys
import tarfile
import time
import zipfile
from collections.abc import Sequence
from dataclasses import dataclass
from pathlib import Path

from conpty_runtime import stage_runtime as stage_conpty_runtime


ROOT_DIR = Path(__file__).resolve().parents[2]
RESOURCE_DIR = ROOT_DIR / "crates" / "app" / "oxideterm-gpui-app" / "resources"
MACOS_INFO_PLIST_EXTENSION_DIR = RESOURCE_DIR / "info"
MACOS_ENTITLEMENTS = RESOURCE_DIR / "OxideTerm.entitlements"
MACOS_DEPLOYMENT_TARGET = "13.0"
MACOS_UNSIGNED_INSTALL_NOTICE = (
    RESOURCE_DIR / "macos" / "unsigned-install-notice.png"
)
MACOS_UNSIGNED_INSTALL_NOTICE_NAME = "READ FIRST - 未签名安装说明.png"
MACOS_UNSIGNED_DMG_BACKGROUND = (
    RESOURCE_DIR / "macos" / "unsigned-dmg-background.png"
)
MACOS_DMG_BACKGROUND_DIR_NAME = ".background"
MACOS_DMG_BACKGROUND_NAME = "unsigned-dmg-background.png"
MACOS_DMG_DETACH_MAX_ATTEMPTS = 5
MACOS_DMG_FORCE_DETACH_MAX_ATTEMPTS = 15
MACOS_DMG_DETACH_RETRY_DELAY_SECONDS = 2
MACOS_DMG_CREATE_MAX_ATTEMPTS = 3
MACOS_DMG_CREATE_RETRY_DELAY_SECONDS = 2
MACOS_RESOURCE_BUSY_EXIT_CODE = 16
DIST_DIR = ROOT_DIR / "dist"
BASE_APP_NAME = "OxideTerm"
STANDARD_APP_IDENTIFIER = "com.oxideterm.app"
APP_PACKAGE = "oxideterm-gpui-app"
APP_BIN = "oxideterm-native"
CLI_PACKAGE = "oxideterm-cli"
CLI_BIN = "oxideterm"
CONNECTION_URI_SCHEMES = ("ssh", "telnet", "mosh", "et", "rdp", "vnc", "spice", "jms")
SESSION_FILE_EXTENSIONS = ("xsh", "xrdp")
OXIDE_BUNDLE_EXTENSION = "oxide"
OXIDE_BUNDLE_MIME_TYPE = "application/x-oxideterm-bundle"
OXIDE_BUNDLE_ICON_NAME = "application-x-oxideterm-bundle"
OXIDE_DOCUMENT_ICNS_NAME = "oxide-document.icns"
OXIDE_DOCUMENT_ICO_NAME = "oxide-document.ico"
UPDATE_HELPER_PACKAGE = "oxideterm-update"
UPDATE_HELPER_BIN = "oxideterm-update-helper"
UPDATE_HELPER_DIR = "tools"
WINDOWS_UPDATE_STAGING_DIR = "install"
WINDOWS_UPDATE_FLAG = "OXIDETERM_UPDATE"
PORTABLE_MARKER_FILENAME = "portable"
PORTABLE_DATA_DIR = "data"
PORTABLE_PLUGINS_DIR = "plugins"
PORTABLE_UPDATE_MANIFEST_FILENAME = "portable-update.json"
PORTABLE_UPDATE_MANIFEST_FORMAT = 1
PACKAGE_VERSION_FILENAME = "VERSION"
LINUX_PACKAGE_KIND_FILENAME = "PACKAGE_KIND"
LINUX_HICOLOR_DIR = Path("usr/share/icons/hicolor")
LINUX_LARGE_ICON_SIZE = "512x512"
THIRD_PARTY_LICENSE_DIR = ROOT_DIR / "licenses" / "third-party"
LINUX_DEB_GRAPHICS_RECOMMENDS = ("libegl1", "libvulkan1")
LINUX_RPM_GRAPHICS_RECOMMENDS = ("libglvnd-egl", "vulkan-loader")
# Optional GStreamer plugin packages stay in Recommends so offline or domestic
# Linux distributions without full multimedia repositories (such as openEuler,
# Kylin, and UOS) can still install OxideTerm cleanly.
LINUX_DEB_MEDIA_RECOMMENDS = (
    "gstreamer1.0-plugins-base", "gstreamer1.0-plugins-good",
    "gstreamer1.0-plugins-bad", "gstreamer1.0-libav",
    "gstreamer1.0-x", "gstreamer1.0-pulseaudio",
)
LINUX_RPM_MEDIA_RECOMMENDS = (
    "gstreamer1-plugins-base", "gstreamer1-plugins-good",
    "gstreamer1-plugins-bad-free", "gstreamer1-plugin-openh264", "openh264",
)
LINUX_MEDIA_FACTORIES = (
    "filesrc", "qtdemux", "decodebin", "playbin", "videoconvert", "videoflip",
    "appsink", "h264parse", "avdec_h264", "typefindfunctions",
    # Preserve native file-preview playback when the AppImage restricts plugin discovery.
    "ximagesink", "autoaudiosink", "pulsesink", "videoscale", "audioconvert", "audioresample",
    "matroskademux", "avidemux", "oggdemux", "flvdemux",
)
LINUX_APPIMAGE_SYSTEM_LIBRARY_PREFIXES = (
    # Core C / glibc runtime
    "ld-linux",
    "libanl.so",
    "libc.so",
    "libdl.so",
    "libm.so",
    "libpthread.so",
    "libresolv.so",
    "librt.so",
    "libutil.so",
    # Core C++ / GCC runtime: bundling older build-container copies shadows the
    # host's libstdc++/libgcc_s and breaks newer Vulkan/Mesa ICDs (missing GLIBCXX_*).
    "libstdc++.so",
    "libgcc_s.so",
    # Host GPU, graphics driver, and display ABI libraries
    "libasound.so",
    "libdrm.so",
    "libdrm_",
    "libEGL.so",
    "libfontconfig.so",
    "libfreetype.so",
    "libgbm.so",
    "libGL.so",
    "libGLdispatch.so",
    "libGLESv2.so",
    "libGLX.so",
    "libOpenGL.so",
    "libvulkan.so",
    "libwayland-client.so",
    "libwayland-cursor.so",
    "libwayland-egl.so",
    "libwayland-server.so",
    "libX11.so",
    "libX11-xcb.so",
    "libxcb.so",
    "libxkbcommon.so",
)
RELEASE_DOCUMENTS = (
    (ROOT_DIR / "LICENSE", "LICENSE"),
    (
        RESOURCE_DIR / "backgrounds" / "LICENSE.md",
        "BACKGROUND-ASSETS-LICENSE.md",
    ),
    (
        THIRD_PARTY_LICENSE_DIR / "ALACRITTY-LICENSE-APACHE",
        "ALACRITTY-LICENSE-APACHE",
    ),
    (
        THIRD_PARTY_LICENSE_DIR / "GPUI-LICENSE-APACHE",
        "GPUI-LICENSE-APACHE",
    ),
    (
        THIRD_PARTY_LICENSE_DIR / "MICROSOFT-TERMINAL-LICENSE-MIT",
        "MICROSOFT-TERMINAL-LICENSE-MIT",
    ),
    (ROOT_DIR / "crates" / "vendor" / "suppaftp" / "LICENSE-MIT", "SUPPAFTP-LICENSE-MIT"),
    (THIRD_PARTY_LICENSE_DIR / "VTE-LICENSE-APACHE", "VTE-LICENSE-APACHE"),
    (THIRD_PARTY_LICENSE_DIR / "VTE-LICENSE-MIT", "VTE-LICENSE-MIT"),
    (THIRD_PARTY_LICENSE_DIR / "VT100-LICENSE-MIT", "VT100-LICENSE-MIT"),
    (ROOT_DIR / "NOTICE", "NOTICE"),
    (THIRD_PARTY_LICENSE_DIR / "DISTRO-ICONS-NOTICE.md", "DISTRO-ICONS-NOTICE.md"),
    (THIRD_PARTY_LICENSE_DIR / "SERVICE-ICONS-NOTICE.md", "SERVICE-ICONS-NOTICE.md"),
    (THIRD_PARTY_LICENSE_DIR / "CC-BY-SA-3.0.txt", "CC-BY-SA-3.0.txt"),
    (THIRD_PARTY_LICENSE_DIR / "CC-BY-SA-4.0.txt", "CC-BY-SA-4.0.txt"),
    (THIRD_PARTY_LICENSE_DIR / "CC-BY-SA-2.5.txt", "CC-BY-SA-2.5.txt"),
    (THIRD_PARTY_LICENSE_DIR / "CC-BY-3.0.txt", "CC-BY-3.0.txt"),
    (THIRD_PARTY_LICENSE_DIR / "CC-BY-4.0.txt", "CC-BY-4.0.txt"),
    (THIRD_PARTY_LICENSE_DIR / "MATERIAL-ICON-THEME-LICENSE-MIT", "MATERIAL-ICON-THEME-LICENSE-MIT"),
    (ROOT_DIR / "README.md", "README.md"),
    (ROOT_DIR / "THIRD_PARTY_NOTICES.md", "THIRD_PARTY_NOTICES.md"),
)


@dataclass(frozen=True)
class ReleaseIdentity:
    channel: str
    app_name: str
    app_identifier: str
    windows_install_dir: str
    windows_registry_key: str
    windows_uninstall_key: str
    linux_package_name: str
    linux_install_dir: str
    linux_desktop_id: str
    # Older launchers and pinned shortcuts still request the short icon name.
    linux_icon_name: str


def run(command: list[str], *, cwd: Path = ROOT_DIR, env: dict[str, str] | None = None) -> None:
    print("+", " ".join(command), flush=True)
    subprocess.run(command, cwd=cwd, env=env, check=True)


def macos_dmg_root_device(attach_plist: bytes) -> str:
    """Return the root disk device created by `hdiutil attach -plist`."""
    payload = plistlib.loads(attach_plist)
    entities = payload.get("system-entities", [])
    devices = [
        (
            entity.get("dev-entry"),
            entity.get("content-hint", ""),
        )
        for entity in entities
        if isinstance(entity, dict)
    ]
    for device, content_hint in devices:
        if (
            isinstance(device, str)
            and isinstance(content_hint, str)
            and content_hint.lower().endswith("_partition_scheme")
        ):
            return device
    for device, _content_hint in devices:
        if isinstance(device, str):
            return device
    raise RuntimeError("hdiutil attach did not report a disk device")


def macos_dmg_devices_from_info_plist(info_plist: bytes) -> set[str]:
    """Collect attached disk devices from `hdiutil info -plist`."""
    payload = plistlib.loads(info_plist)
    return {
        device
        for image in payload.get("images", [])
        if isinstance(image, dict)
        for entity in image.get("system-entities", [])
        if isinstance(entity, dict)
        if isinstance((device := entity.get("dev-entry")), str)
    }


def macos_dmg_device_is_attached(device: str) -> bool:
    """Return whether the specified root device still belongs to a disk image."""
    command = ["hdiutil", "info", "-plist"]
    print("+", " ".join(command), flush=True)
    result = subprocess.run(
        command,
        cwd=ROOT_DIR,
        stdout=subprocess.PIPE,
        check=True,
    )
    return device in macos_dmg_devices_from_info_plist(result.stdout)


def attach_macos_dmg(image_path: Path, mount_point: Path) -> str:
    """Attach a writable DMG and return the root device that must be detached."""
    command = [
        "hdiutil",
        "attach",
        "-plist",
        "-readwrite",
        "-noverify",
        "-noautoopen",
        "-mountpoint",
        str(mount_point),
        str(image_path),
    ]
    print("+", " ".join(command), flush=True)
    result = subprocess.run(
        command,
        cwd=ROOT_DIR,
        stdout=subprocess.PIPE,
        check=True,
    )
    device = macos_dmg_root_device(result.stdout)
    print(f"+ attached DMG root device: {device}", flush=True)
    return device


def detach_macos_dmg(device: str) -> None:
    """Detach a DMG after transient macOS filesystem users release it."""
    detach_phases = (
        ("detach", ["hdiutil", "detach", device], MACOS_DMG_DETACH_MAX_ATTEMPTS),
        (
            "force-detach",
            ["hdiutil", "detach", "-force", device],
            MACOS_DMG_FORCE_DETACH_MAX_ATTEMPTS,
        ),
    )
    for phase_name, detach_command, maximum_attempts in detach_phases:
        for attempt in range(1, maximum_attempts + 1):
            try:
                run(detach_command)
                return
            except subprocess.CalledProcessError as error:
                if error.returncode != MACOS_RESOURCE_BUSY_EXIT_CODE:
                    raise

                # hdiutil can return EBUSY after an asynchronous detach has
                # already removed the image. The root device remains the only
                # stable identity after an APFS volume disappears.
                if not macos_dmg_device_is_attached(device):
                    return
                if attempt == maximum_attempts:
                    if phase_name == "force-detach":
                        raise
                    break

                print(
                    f"warning: DMG is still busy; retrying {phase_name} "
                    f"({attempt}/{maximum_attempts})",
                    file=sys.stderr,
                )
                time.sleep(MACOS_DMG_DETACH_RETRY_DELAY_SECONDS)


def host_triple() -> str:
    output = subprocess.check_output(["rustc", "-vV"], text=True)
    for line in output.splitlines():
        if line.startswith("host:"):
            return line.split(":", 1)[1].strip()
    raise RuntimeError("rustc -vV did not report a host triple")


def workspace_version() -> str:
    in_workspace_package = False
    for line in (ROOT_DIR / "Cargo.toml").read_text(encoding="utf-8").splitlines():
        stripped = line.strip()
        if stripped == "[workspace.package]":
            in_workspace_package = True
            continue
        if in_workspace_package and stripped.startswith("["):
            break
        if in_workspace_package and stripped.startswith("version"):
            return stripped.split('"', 2)[1]
    raise RuntimeError("workspace.package version not found")


def raw_release_version() -> str:
    return os.environ.get("OXIDETERM_VERSION") or workspace_version()


def normalized_version(raw: str) -> str:
    for prefix in ("refs/tags/", "native-v", "gpui-v", "v"):
        if raw.startswith(prefix):
            raw = raw[len(prefix) :]
    return raw


def validate_release_version(raw: str, version: str) -> None:
    """Reject artifacts whose filename version differs from the compiled version."""
    compiled_version = workspace_version()
    if version != compiled_version:
        raise RuntimeError(
            f"release version {version!r} from {raw!r} does not match "
            f"workspace version {compiled_version!r}; run scripts/release/bump_version.py first"
        )


def release_channel(raw: str, version: str) -> str:
    raw_lower = raw.lower()
    version_lower = version.lower()
    if raw_lower.startswith("gpui-v") or "gpui-preview" in version_lower:
        return "gpui-preview"
    if version_lower.partition("-")[2].partition(".")[0] == "beta":
        return "beta"
    if raw_lower.startswith("native-v") or "native-preview" in version_lower or "rustnative-preview" in version_lower:
        return "native-preview"
    if "-" in version:
        return "preview"
    return "stable"


def release_identity(raw: str, version: str) -> ReleaseIdentity:
    channel = release_channel(raw, version)
    # Beta replaces the standard installation without becoming a stable release.
    if channel in {"stable", "beta"}:
        return ReleaseIdentity(
            channel=channel,
            app_name=BASE_APP_NAME,
            app_identifier=STANDARD_APP_IDENTIFIER,
            windows_install_dir=rf"$LOCALAPPDATA\Programs\{BASE_APP_NAME}",
            windows_registry_key=BASE_APP_NAME,
            windows_uninstall_key=BASE_APP_NAME,
            linux_package_name="oxideterm",
            linux_install_dir="oxideterm",
            linux_desktop_id=STANDARD_APP_IDENTIFIER,
            linux_icon_name="oxideterm",
        )

    if channel == "gpui-preview":
        suffix = "GPUI Preview"
        app_name = f"{BASE_APP_NAME} {suffix}"
        return ReleaseIdentity(
            channel=channel,
            app_name=app_name,
            app_identifier="com.oxideterm.gpuiPreview",
            windows_install_dir=rf"$LOCALAPPDATA\Programs\{app_name}",
            windows_registry_key=app_name,
            windows_uninstall_key=app_name,
            linux_package_name="oxideterm-gpui-preview",
            linux_install_dir="oxideterm-gpui-preview",
            linux_desktop_id="com.oxideterm.gpuiPreview",
            linux_icon_name="oxideterm-gpui-preview",
        )

    app_name = f"{BASE_APP_NAME} Preview"
    return ReleaseIdentity(
        channel=channel,
        app_name=app_name,
        app_identifier="com.oxideterm.preview",
        windows_install_dir=rf"$LOCALAPPDATA\Programs\{app_name}",
        windows_registry_key=app_name,
        windows_uninstall_key=app_name,
        linux_package_name="oxideterm-preview",
        linux_install_dir="oxideterm-preview",
        linux_desktop_id="com.oxideterm.preview",
        linux_icon_name="oxideterm-preview",
    )


def target_label(triple: str) -> str:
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
    return labels.get(triple, triple.replace("-", "_"))


def release_binary(target: str, target_was_explicit: bool, name: str) -> Path:
    binary_name = f"{name}.exe" if "windows" in target else name
    if target_was_explicit:
        return ROOT_DIR / "target" / target / "release" / binary_name
    return ROOT_DIR / "target" / "release" / binary_name


def make_executable(path: Path) -> None:
    if os.name == "nt":
        return
    mode = path.stat().st_mode
    path.chmod(mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)


def copy_tree(src: Path, dst: Path) -> None:
    if dst.exists():
        shutil.rmtree(dst)
    shutil.copytree(src, dst)


def copy_release_documents(dst: Path) -> None:
    """Copy the license and generated dependency notices shipped with binaries."""
    dst.mkdir(parents=True, exist_ok=True)
    for source, destination_name in RELEASE_DOCUMENTS:
        if not source.is_file():
            raise FileNotFoundError(f"release document not found: {source}")
        shutil.copy2(source, dst / destination_name)


def write_package_version(dst: Path, version: str) -> None:
    """Persist the exact workspace version inside every release package."""
    dst.mkdir(parents=True, exist_ok=True)
    (dst / PACKAGE_VERSION_FILENAME).write_text(f"{version}\n", encoding="utf-8")


def copy_icon_resources(dst: Path, target: str) -> None:
    """Copy only desktop-runtime icons needed for the target platform.

    Mobile icon sets (`android/`, `ios/`), UWP Store tile PNGs, `.DS_Store`,
    duplicated `icon.icns`, and Windows-only `.ico` files on non-Windows targets
    remain in the repository without bloating desktop release packages.
    """
    src_root = RESOURCE_DIR / "icons"
    if not src_root.exists():
        raise FileNotFoundError(f"required resource directory not found: {src_root}")
    is_windows = "windows" in target

    variants_src = src_root / "variants"
    if variants_src.is_dir():
        variants_dst = dst / "variants"
        variants_dst.mkdir(parents=True, exist_ok=True)
        for item in sorted(variants_src.iterdir()):
            if not item.is_file():
                continue
            if item.suffix == ".png" or (is_windows and item.suffix == ".ico"):
                shutil.copy2(item, variants_dst / item.name)

    if is_windows:
        for icon_name in ("icon.ico", OXIDE_DOCUMENT_ICO_NAME):
            win_ico = src_root / icon_name
            if win_ico.is_file():
                dst.mkdir(parents=True, exist_ok=True)
                shutil.copy2(win_ico, dst / win_ico.name)


def copy_runtime_resources(dst: Path, target: str) -> None:
    dst.mkdir(parents=True, exist_ok=True)
    # Remote desktop helpers and remote agent binaries are distributed through
    # the plugin catalog rather than bundled inside desktop release packages.
    copy_icon_resources(dst / "icons", target)

    # Do not copy stale CLI binaries for other platforms. The app resolves the
    # host-specific subdirectory first and only falls back to scanning when it is
    # missing, so release packages must contain exactly the current target CLI.
    cli_source = RESOURCE_DIR / "cli-bin" / target
    if not cli_source.exists():
        raise FileNotFoundError(f"target CLI resource directory not found: {cli_source}")
    copy_tree(cli_source, dst / "cli-bin" / target)

    if "windows" in target:
        stage_conpty_runtime(dst, target)


def nsis_path(path: Path) -> str:
    return str(path.resolve()).replace("\\", "\\\\")


def nsis_string(value: str) -> str:
    return value.replace("$", "$$").replace('"', "$\\\"")


def find_makensis() -> str | None:
    found = shutil.which("makensis")
    if found:
        return found
    for env_name in ("ProgramFiles(x86)", "ProgramFiles"):
        root = os.environ.get(env_name)
        if not root:
            continue
        candidate = Path(root) / "NSIS" / "makensis.exe"
        if candidate.exists():
            return str(candidate)
    return None


def native_cargo_build_env(target: str) -> dict[str, str]:
    env = os.environ.copy()
    if target.endswith("apple-darwin"):
        # Match the bundle's support floor instead of Rust's architecture-specific defaults.
        env["MACOSX_DEPLOYMENT_TARGET"] = MACOS_DEPLOYMENT_TARGET
        # Release builds must use the system GSS framework even when Homebrew
        # exposes an alternative Kerberos implementation through pkg-config.
        env["LIBGSSAPI_IMPL"] = "apple"
        # Without an explicit deployment target the linker omits the
        # LC_BUILD_VERSION load command, so vtool reports no build version.
        env.setdefault("MACOSX_DEPLOYMENT_TARGET", "13.0")
    return env


def build_release_binaries(target: str, target_was_explicit: bool) -> tuple[Path, Path]:
    # Build all three release binaries in one Cargo invocation so workspace
    # feature unification happens once and shared dependencies are not compiled
    # two or three times under different feature hashes.
    args = [
        "cargo",
        "build",
        "--release",
        "-p",
        CLI_PACKAGE,
        "-p",
        APP_PACKAGE,
        "-p",
        UPDATE_HELPER_PACKAGE,
        "--bins",
    ]
    if target_was_explicit:
        args.extend(["--target", target])
    run(args, env=native_cargo_build_env(target))

    cli_source = release_binary(target, target_was_explicit, CLI_BIN)
    if not cli_source.exists():
        raise FileNotFoundError(f"CLI binary not found: {cli_source}")
    cli_out_dir = RESOURCE_DIR / "cli-bin" / target
    cli_out_dir.mkdir(parents=True, exist_ok=True)
    cli_dest = cli_out_dir / cli_source.name
    shutil.copy2(cli_source, cli_dest)
    make_executable(cli_dest)
    print(f"CLI artifact written to {cli_dest}")

    app_binary = release_binary(target, target_was_explicit, APP_BIN)
    if not app_binary.exists():
        raise FileNotFoundError(f"app binary not found: {app_binary}")

    update_helper = release_binary(target, target_was_explicit, UPDATE_HELPER_BIN)
    if not update_helper.exists():
        raise FileNotFoundError(f"update helper binary not found: {update_helper}")

    return app_binary, update_helper


def zip_directory(src: Path, dest: Path) -> None:
    with zipfile.ZipFile(dest, "w", compression=zipfile.ZIP_DEFLATED) as archive:
        for path in sorted(src.rglob("*")):
            arcname = path.relative_to(src.parent)
            info = zipfile.ZipInfo.from_file(path, arcname.as_posix())
            if path.is_dir():
                archive.writestr(info, b"")
                continue
            if os.name != "nt" and os.access(path, os.X_OK):
                info.external_attr = (0o100755 & 0xFFFF) << 16
            with path.open("rb") as file:
                archive.writestr(info, file.read())


def find_7zip() -> str | None:
    for name in ("7z", "7zz", "7za"):
        found = shutil.which(name)
        if found:
            return found
    return None


def archive_windows_portable(package_root: Path, dest: Path) -> None:
    if dest.exists():
        dest.unlink()
    if seven_zip := find_7zip():
        # Keep the published artifact name as .zip while using 7-Zip's stronger
        # Deflate settings to avoid a much larger portable package than NSIS.
        run(
            [
                seven_zip,
                "a",
                "-tzip",
                "-mx=9",
                "-mfb=258",
                "-mpass=15",
                str(dest),
                package_root.name,
            ],
            cwd=package_root.parent,
        )
        return
    zip_directory(package_root, dest)


def require_tool(name: str) -> str:
    tool = shutil.which(name)
    if tool:
        return tool
    raise RuntimeError(f"required packaging tool not found: {name}")


def read_macos_info_plist_extension(path: Path) -> dict:
    text = path.read_text(encoding="utf-8")
    try:
        loaded = plistlib.loads(text.encode("utf-8"))
    except plistlib.InvalidFileException:
        # cargo-bundle accepts plist fragments containing only <key>/<value>
        # pairs. The native packager writes Info.plist itself, so wrap those
        # fragments before merging them into the generated bundle plist.
        wrapped = (
            '<?xml version="1.0" encoding="UTF-8"?>'
            '<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" '
            '"https://www.apple.com/DTDs/PropertyList-1.0.dtd">'
            '<plist version="1.0"><dict>'
            f"{text}"
            "</dict></plist>"
        )
        loaded = plistlib.loads(wrapped.encode("utf-8"))
    if not isinstance(loaded, dict):
        raise RuntimeError(f"macOS Info.plist extension must be a dict: {path}")
    return loaded


def merge_plist_value(existing: object, incoming: object) -> object:
    if isinstance(existing, dict) and isinstance(incoming, dict):
        merged = dict(existing)
        merged.update(incoming)
        return merged
    return incoming


def merge_macos_info_plist_extensions(plist: dict) -> dict:
    merged = dict(plist)
    if not MACOS_INFO_PLIST_EXTENSION_DIR.exists():
        return merged
    for extension in sorted(MACOS_INFO_PLIST_EXTENSION_DIR.glob("*.plist")):
        for key, value in read_macos_info_plist_extension(extension).items():
            merged[key] = merge_plist_value(merged[key], value) if key in merged else value
    return merged


def macos_bundle_version_fields(version: str) -> dict[str, str]:
    # macOS bundle version fields use the numeric core, not the release channel.
    numeric_version = version.partition("+")[0].partition("-")[0]
    return {
        "CFBundleShortVersionString": numeric_version,
        "CFBundleVersion": numeric_version,
        "OxideTermVersion": version,
    }


MACOS_BUNDLE_LOCALIZATIONS = (
    "en",
    "zh-Hans",
    "zh-Hant",
    "ja",
    "ko",
    "fr",
    "de",
    "es",
    "it",
    "pt-BR",
    "vi",
)


def build_macos_info_plist(version: str, identity: ReleaseIdentity) -> dict:
    plist = {
        "CFBundleDevelopmentRegion": "en",
        # Declare supported localizations so AppKit panels (NSOpenPanel / NSSavePanel)
        # and native menus follow the user's macOS language instead of falling back to English.
        "CFBundleLocalizations": list(MACOS_BUNDLE_LOCALIZATIONS),
        "CFBundleAllowMixedLocalizations": True,
        "CFBundleDisplayName": identity.app_name,
        "CFBundleExecutable": APP_BIN,
        "CFBundleIconFile": "icon.icns",
        "CFBundleIdentifier": identity.app_identifier,
        "CFBundleInfoDictionaryVersion": "6.0",
        "CFBundleName": identity.app_name,
        "CFBundlePackageType": "APPL",
        **macos_bundle_version_fields(version),
        "LSMinimumSystemVersion": MACOS_DEPLOYMENT_TARGET,
        "NSHighResolutionCapable": True,
        "CFBundleURLTypes": [
            {
                "CFBundleTypeRole": "Viewer",
                "CFBundleURLName": f"{identity.app_identifier}.connection-uri",
                "CFBundleURLSchemes": list(CONNECTION_URI_SCHEMES),
            }
        ],
        "CFBundleDocumentTypes": [
            {
                "CFBundleTypeName": "OxideTerm Configuration Archive",
                "CFBundleTypeRole": "Editor",
                "LSHandlerRank": "Owner",
                "CFBundleTypeIconFile": OXIDE_DOCUMENT_ICNS_NAME,
                "LSItemContentTypes": [f"{identity.app_identifier}.oxide-bundle"],
                "CFBundleTypeExtensions": [OXIDE_BUNDLE_EXTENSION],
            },
            {
                "CFBundleTypeName": "Xshell Session",
                "CFBundleTypeRole": "Viewer",
                "LSHandlerRank": "Alternate",
                "CFBundleTypeExtensions": list(SESSION_FILE_EXTENSIONS),
            },
        ],
        "UTExportedTypeDeclarations": [
            {
                "UTTypeIdentifier": f"{identity.app_identifier}.oxide-bundle",
                "UTTypeDescription": "OxideTerm Configuration Archive",
                "UTTypeConformsTo": ["public.data"],
                "UTTypeIconFile": OXIDE_DOCUMENT_ICNS_NAME,
                "UTTypeTagSpecification": {
                    "public.filename-extension": [OXIDE_BUNDLE_EXTENSION],
                    "public.mime-type": [OXIDE_BUNDLE_MIME_TYPE],
                },
            }
        ],
    }
    return merge_macos_info_plist_extensions(plist)


def macos_signing_identity() -> str:
    return os.environ.get("MACOS_CODESIGN_IDENTITY", "-").strip() or "-"


def macos_codesign_command(
    codesign: str, path: Path, *, entitlements: Path | None = None
) -> list[str]:
    command = [codesign, "--force"]
    signing_identity = macos_signing_identity()
    if signing_identity != "-":
        if path.suffix != ".dmg":
            command.extend(["--options", "runtime"])
        command.append("--timestamp")
        if keychain := os.environ.get("MACOS_SIGNING_KEYCHAIN"):
            command.extend(["--keychain", keychain])
    if entitlements is not None:
        command.extend(["--entitlements", str(entitlements)])
    command.extend(["--sign", signing_identity, str(path)])
    return command


def should_include_macos_unsigned_install_notice(identity: ReleaseIdentity) -> bool:
    """Include Gatekeeper help in an unsigned DMG for the standard app."""
    return identity.app_identifier == STANDARD_APP_IDENTIFIER and macos_signing_identity() == "-"


def copy_macos_unsigned_install_notice(
    dmg_root: Path, identity: ReleaseIdentity
) -> bool:
    """Copy the visible Gatekeeper guide into an eligible DMG staging root."""
    if not should_include_macos_unsigned_install_notice(identity):
        return False
    shutil.copy2(
        MACOS_UNSIGNED_INSTALL_NOTICE,
        dmg_root / MACOS_UNSIGNED_INSTALL_NOTICE_NAME,
    )
    background_dir = dmg_root / MACOS_DMG_BACKGROUND_DIR_NAME
    background_dir.mkdir(exist_ok=True)
    shutil.copy2(
        MACOS_UNSIGNED_DMG_BACKGROUND,
        background_dir / MACOS_DMG_BACKGROUND_NAME,
    )
    return True


def macos_dmg_finder_script() -> str:
    """Return the Finder layout script for the unsigned standard app DMG."""
    return f'''
on run argv
    set mountPath to item 1 of argv
    set appName to item 2 of argv
    set noticeName to item 3 of argv
    set dmgFolder to POSIX file mountPath as alias
    tell application "Finder"
        open dmgFolder
        set dmgWindow to container window of dmgFolder
        set current view of dmgWindow to icon view
        set toolbar visible of dmgWindow to false
        set statusbar visible of dmgWindow to false
        set pathbar visible of dmgWindow to false
        set bounds of dmgWindow to {{120, 120, 840, 600}}
        set theViewOptions to icon view options of dmgWindow
        set arrangement of theViewOptions to not arranged
        set icon size of theViewOptions to 96
        set text size of theViewOptions to 13
        set background picture of theViewOptions to file "{MACOS_DMG_BACKGROUND_DIR_NAME}:{MACOS_DMG_BACKGROUND_NAME}" of dmgFolder
        set position of item appName of dmgFolder to {{180, 205}}
        set position of item "Applications" of dmgFolder to {{540, 205}}
        set position of item noticeName of dmgFolder to {{620, 390}}
        update dmgFolder without registering applications
        delay 1
        close dmgWindow
    end tell
end run
'''.strip()


def create_macos_disk_image(
    source: Path, destination: Path, volume_name: str, image_format: str
) -> None:
    command = [
        "hdiutil", "create", "-volname", volume_name,
        "-srcfolder", str(source), "-ov", "-format", image_format, str(destination),
    ]
    env = os.environ.copy()
    env["LC_ALL"] = "C"
    for attempt in range(1, MACOS_DMG_CREATE_MAX_ATTEMPTS + 1):
        print("+", " ".join(command), flush=True)
        try:
            result = subprocess.run(
                command, cwd=ROOT_DIR, env=env, check=True,
                text=True, stderr=subprocess.PIPE,
            )
        except subprocess.CalledProcessError as error:
            diagnostic = error.stderr or ""
            if diagnostic:
                print(diagnostic, end="", file=sys.stderr, flush=True)
            # Unlike detach, create can report EBUSY as exit 1; preserve the
            # diagnostic and retry only that transient failure, never all errors.
            busy = (
                error.returncode == MACOS_RESOURCE_BUSY_EXIT_CODE
                or "Resource busy" in diagnostic
            )
            if not busy or attempt == MACOS_DMG_CREATE_MAX_ATTEMPTS:
                raise
            print(
                "warning: DMG creation is busy; retrying "
                f"({attempt}/{MACOS_DMG_CREATE_MAX_ATTEMPTS})",
                file=sys.stderr, flush=True,
            )
            time.sleep(MACOS_DMG_CREATE_RETRY_DELAY_SECONDS)
        else:
            if result.stderr:
                print(result.stderr, end="", file=sys.stderr, flush=True)
            return


def create_macos_dmg(
    dmg_root: Path, dmg_path: Path, identity: ReleaseIdentity
) -> None:
    """Create a compressed DMG, applying Finder chrome when it is available."""
    if not should_include_macos_unsigned_install_notice(identity):
        create_macos_disk_image(dmg_root, dmg_path, identity.app_name, "ULMO")
        return

    writable_dmg = dmg_path.with_name(f".{dmg_path.stem}.writable.dmg")
    mount_point = dmg_path.with_name(f".{dmg_path.stem}.mount")
    writable_dmg.unlink(missing_ok=True)
    if mount_point.exists():
        shutil.rmtree(mount_point)
    mount_point.mkdir()

    create_macos_disk_image(dmg_root, writable_dmg, identity.app_name, "UDRW")
    attached_device: str | None = None
    try:
        attached_device = attach_macos_dmg(writable_dmg, mount_point)
        layout = subprocess.run(
            [
                "osascript",
                "-e",
                macos_dmg_finder_script(),
                str(mount_point),
                f"{identity.app_name}.app",
                MACOS_UNSIGNED_INSTALL_NOTICE_NAME,
            ],
            cwd=ROOT_DIR,
            text=True,
            capture_output=True,
            check=False,
        )
        if layout.returncode != 0:
            print(
                "warning: Finder DMG layout was unavailable; using default icon positions: "
                f"{layout.stderr.strip()}",
                file=sys.stderr,
            )
        subprocess.run(["sync"], check=True)
    finally:
        if attached_device is not None:
            detach_macos_dmg(attached_device)
        if mount_point.exists():
            shutil.rmtree(mount_point)

    run(
        [
            "hdiutil",
            "convert",
            str(writable_dmg),
            "-ov",
            "-format",
            "ULMO",
            "-o",
            str(dmg_path),
        ]
    )
    writable_dmg.unlink(missing_ok=True)


def sign_macos_path(path: Path, *, entitlements: Path | None = None) -> None:
    codesign = require_tool("codesign")
    # Ad-hoc signing does not notarize the app, but it keeps stripped preview
    # bundles launchable on Apple Silicon instead of producing a damaged-app error.
    run(macos_codesign_command(codesign, path, entitlements=entitlements))


def is_macos_binary(path: Path) -> bool:
    """Return whether `path` contains Mach-O code that needs its own signature."""
    if path.is_symlink() or not path.is_file():
        return False
    file_tool = require_tool("file")
    description = subprocess.check_output(
        [file_tool, "-b", str(path)], text=True, stderr=subprocess.DEVNULL
    )
    return "Mach-O" in description


def macos_binary_paths(root: Path) -> list[Path]:
    return [path for path in sorted(root.rglob("*")) if is_macos_binary(path)]


def verify_macos_signature(
    path: Path, *, deep: bool = False, developer_id: bool = True
) -> None:
    command = [require_tool("codesign"), "--verify", "--strict"]
    if deep:
        command.append("--deep")
    if developer_id:
        command.append(
            "-R=anchor apple generic and certificate leaf[field.1.2.840.113635.100.6.1.13] exists"
        )
    result = subprocess.run(
        [*command, str(path)], text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT
    )
    if result.returncode != 0:
        raise RuntimeError(f"macOS signature verification failed for {path}:\n{result.stdout.strip()}")


def verify_macos_app_signature(app_dir: Path, *, developer_id: bool = True) -> None:
    verify_macos_signature(app_dir, deep=True, developer_id=developer_id)
    # Resources code is sealed as data and isn't recursively verified by codesign.
    for path in macos_binary_paths(app_dir / "Contents" / "Resources"):
        verify_macos_signature(path, developer_id=developer_id)


def sign_macos_app_bundle(app_dir: Path) -> None:
    contents = app_dir / "Contents"
    main_executable = contents / "MacOS" / APP_BIN
    for path in macos_binary_paths(contents):
        if path != main_executable:
            sign_macos_path(path)

    nested_bundles = (
        path for path in contents.rglob("*")
        if path.suffix in {".framework", ".app", ".xpc", ".appex"}
        and path.is_dir() and not path.is_symlink()
    )
    for bundle in sorted(nested_bundles, key=lambda path: (-len(path.parts), path)):
        sign_macos_path(bundle)

    # Signing the bundle signs its main executable. Helpers don't run Wasmtime.
    sign_macos_path(app_dir, entitlements=MACOS_ENTITLEMENTS)
    verify_macos_app_signature(app_dir, developer_id=macos_signing_identity() != "-")


def sign_macos_portable_tree(package_root: Path, main_executable: Path) -> None:
    """Sign every Mach-O payload because a portable directory is not a bundle."""
    developer_id = macos_signing_identity() != "-"
    for path in macos_binary_paths(package_root):
        entitlements = MACOS_ENTITLEMENTS if path == main_executable else None
        sign_macos_path(path, entitlements=entitlements)
        verify_macos_signature(path, developer_id=developer_id)


def macos_notary_options() -> list[str] | None:
    key_path = os.environ.get("MACOS_NOTARY_KEY_PATH", "").strip()
    key_id = os.environ.get("MACOS_NOTARY_KEY_ID", "").strip()
    issuer_id = os.environ.get("MACOS_NOTARY_ISSUER_ID", "").strip()
    configured = [bool(key_path), bool(key_id), bool(issuer_id)]
    if not any(configured):
        return None
    if not all(configured):
        raise RuntimeError("macOS notarization requires key path, key id, and issuer id")
    if macos_signing_identity() == "-":
        raise RuntimeError("macOS notarization requires a Developer ID signing identity")
    return ["--key", key_path, "--key-id", key_id, "--issuer", issuer_id]


def macos_notary_request(action: str, target: str, options: list[str]) -> dict:
    # An interrupted wait only loses the connection, not the submission.
    retries = iter((10, 30) if action == "wait" else ())
    while True:
        response = subprocess.run(
            [
                "xcrun", "notarytool", action, target,
                *options, "--output-format", "json",
            ],
            cwd=ROOT_DIR,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            check=False,
        )
        print(response.stdout, end="", flush=True)
        print(response.stderr, end="", file=sys.stderr, flush=True)
        if response.returncode == 0:
            return json.loads(response.stdout)
        if re.search(r"NSURLErrorDomain Code=-(?:1001|1005|1009)\b", response.stderr):
            delay = next(retries, None)
            if delay is not None:
                print(f"Retrying notarization status for {target} in {delay}s.", flush=True)
                time.sleep(delay)
                continue
        raise RuntimeError(f"notarytool {action} failed (exit {response.returncode})")


def wait_for_macos_notarization(path: Path, submission_id: str, options: list[str]) -> None:
    print(f"Waiting for macOS notarization of {path.name} ({submission_id}).", flush=True)
    try:
        status = macos_notary_request("wait", submission_id, options)["status"]
        if status != "Accepted":
            raise RuntimeError(f"macOS notarization for {path.name} ended with status {status}")
        print(f"macOS notarization accepted for {path.name} ({submission_id}).", flush=True)
    except (RuntimeError, OSError, ValueError, KeyError):
        try:
            macos_notary_request("log", submission_id, options)
        except (RuntimeError, OSError, ValueError) as log_error:
            print(f"Could not retrieve notarization log for {submission_id}: {log_error}", flush=True)
        raise


def notarize_macos_distribution(
    app_dir: Path, disk_image: Path, portable_dir: Path, options: list[str]
) -> None:
    # Notary accepts ZIP for loose binaries, not the tarball we distribute.
    portable_zip = DIST_DIR / f".{portable_dir.name}-notarization.zip"
    try:
        zip_macos_app_bundle(portable_dir, portable_zip)
        submissions = []
        for path in (disk_image, portable_zip):
            print(f"Submitting {path.name} for macOS notarization.", flush=True)
            submission_id = macos_notary_request("submit", str(path), options)["id"]
            print(f"Submitted {path.name} for macOS notarization ({submission_id}).", flush=True)
            submissions.append((path, submission_id))
        for path, submission_id in submissions:
            wait_for_macos_notarization(path, submission_id, options)
    finally:
        portable_zip.unlink(missing_ok=True)

    # The disk image submission covers the same signed app we ship in the update ZIP.
    for path in (disk_image, app_dir):
        run(["xcrun", "stapler", "staple", str(path)])


def find_signtool() -> str | None:
    found = shutil.which("signtool")
    if found:
        return found
    kits_root = os.environ.get("ProgramFiles(x86)")
    if not kits_root:
        return None
    candidates = sorted(
        Path(kits_root).glob("Windows Kits/10/bin/*/x64/signtool.exe"),
        reverse=True,
    )
    return str(candidates[0]) if candidates else None


def sign_windows_file(path: Path) -> None:
    """Authenticode-sign a release file using a pre-imported certificate."""
    thumbprint = os.environ.get("WINDOWS_SIGN_CERT_SHA1", "").strip().replace(" ", "")
    if not thumbprint:
        return
    signtool = find_signtool()
    if not signtool:
        raise RuntimeError("WINDOWS_SIGN_CERT_SHA1 is set but signtool was not found")
    timestamp_url = os.environ.get(
        "WINDOWS_SIGN_TIMESTAMP_URL", "http://timestamp.digicert.com"
    )
    run(
        [
            signtool,
            "sign",
            "/fd",
            "SHA256",
            "/td",
            "SHA256",
            "/tr",
            timestamp_url,
            "/sha1",
            thumbprint,
            str(path),
        ]
    )
    run([signtool, "verify", "/pa", "/v", str(path)])


def zip_macos_app_bundle(app_dir: Path, dest: Path) -> None:
    ditto = require_tool("ditto")
    if dest.exists():
        dest.unlink()
    # ditto preserves macOS bundle metadata and code-signing state; Python zip
    # is fine for generic archives but can break .app signature metadata.
    run([ditto, "-c", "-k", "--keepParent", app_dir.name, str(dest)], cwd=app_dir.parent)


def archive_macos_tauri_bundle(app_dir: Path, dest: Path) -> None:
    """Create the app.tar.gz shape consumed by the OxideTerm 1.x updater."""
    if dest.exists():
        dest.unlink()
    with tarfile.open(dest, "w:gz", format=tarfile.PAX_FORMAT) as archive:
        archive.add(app_dir, arcname=app_dir.name)


def write_portable_update_manifest(
    package_root: Path, binary: Path, update_helper: Path
) -> None:
    """Declare exactly which package-owned entries may be replaced in place."""
    managed_entries = [
        binary.name,
        "resources",
        *(destination_name for _source, destination_name in RELEASE_DOCUMENTS),
        PACKAGE_VERSION_FILENAME,
        PORTABLE_MARKER_FILENAME,
        UPDATE_HELPER_DIR,
        PORTABLE_UPDATE_MANIFEST_FILENAME,
    ]
    manifest = {
        "formatVersion": PORTABLE_UPDATE_MANIFEST_FORMAT,
        "appExecutable": binary.name,
        "updateHelper": f"{UPDATE_HELPER_DIR}/{update_helper.name}",
        "managedEntries": managed_entries,
    }
    (package_root / PORTABLE_UPDATE_MANIFEST_FILENAME).write_text(
        json.dumps(manifest, indent=2) + "\n",
        encoding="utf-8",
    )


def stage_portable_package(
    binary: Path,
    update_helper: Path,
    target: str,
    version: str,
    label: str,
) -> Path:
    package_root = DIST_DIR / f"OxideTerm_{version}_{label}_portable"
    if package_root.exists():
        shutil.rmtree(package_root)
    (package_root / "resources").mkdir(parents=True)

    binary_dest = package_root / binary.name
    shutil.copy2(binary, binary_dest)
    make_executable(binary_dest)
    helper_dest = package_root / UPDATE_HELPER_DIR / update_helper.name
    helper_dest.parent.mkdir(parents=True)
    shutil.copy2(update_helper, helper_dest)
    make_executable(helper_dest)
    copy_runtime_resources(package_root / "resources", target)
    copy_release_documents(package_root)
    write_package_version(package_root, version)
    (package_root / PORTABLE_MARKER_FILENAME).touch()
    write_portable_update_manifest(package_root, binary, update_helper)
    # Ship the documented manual-install location and keep first launch
    # predictable even before the runtime plugin registry initializes it.
    (package_root / PORTABLE_DATA_DIR / PORTABLE_PLUGINS_DIR).mkdir(parents=True)

    if "apple-darwin" in target:
        # Standalone helpers are outside an app bundle, so each Mach-O file must
        # be signed and included in its own notarization submission.
        sign_macos_portable_tree(package_root, binary_dest)
    return package_root


def archive_portable_package(package_root: Path, target: str) -> None:
    if "windows" in target:
        archive_windows_portable(
            package_root,
            package_root.with_name(f"{package_root.name}.zip"),
        )
    else:
        archive_path = package_root.with_name(f"{package_root.name}.tar.gz")
        with tarfile.open(archive_path, "w:gz") as archive:
            archive.add(package_root, arcname=package_root.name)
    shutil.rmtree(package_root)


def create_portable_package(
    binary: Path, update_helper: Path, target: str, version: str, label: str
) -> None:
    package_root = stage_portable_package(binary, update_helper, target, version, label)
    archive_portable_package(package_root, target)


def stage_windows_installer_root(
    binary: Path, target: str, version: str, label: str, update_helper: Path
) -> Path:
    installer_root = DIST_DIR / f"nsis-{label}"
    if installer_root.exists():
        shutil.rmtree(installer_root)
    (installer_root / "resources").mkdir(parents=True)
    (installer_root / UPDATE_HELPER_DIR).mkdir(parents=True)

    shutil.copy2(binary, installer_root / binary.name)
    shutil.copy2(update_helper, installer_root / UPDATE_HELPER_DIR / update_helper.name)
    copy_runtime_resources(installer_root / "resources", target)
    copy_release_documents(installer_root)
    write_package_version(installer_root, version)
    return installer_root


def create_windows_installer(
    binary: Path,
    update_helper: Path,
    target: str,
    version: str,
    label: str,
    identity: ReleaseIdentity,
) -> None:
    makensis = find_makensis()
    if not makensis:
        raise RuntimeError("makensis not found; install NSIS before packaging Windows installers")

    installer_root = stage_windows_installer_root(binary, target, version, label, update_helper)
    installer_path = DIST_DIR / f"OxideTerm_{version}_{label}-setup.exe"
    script_path = DIST_DIR / f"OxideTerm_{version}_{label}.nsi"
    icon_path = RESOURCE_DIR / "icons" / "icon.ico"

    script = windows_installer_script(
        binary=binary,
        version=version,
        identity=identity,
        installer_root=installer_root,
        installer_path=installer_path,
        icon_path=icon_path,
    )
    # NSIS uses the Windows code page for unmarked scripts, even with Unicode true.
    script_path.write_text(script + "\n", encoding="utf-8-sig")
    run([makensis, str(script_path)])
    sign_windows_file(installer_path)
    shutil.rmtree(installer_root)
    script_path.unlink(missing_ok=True)


def windows_protocol_registration_script(
    identity: ReleaseIdentity, binary_name: str
) -> str:
    # Capabilities make OxideTerm an available handler without replacing the
    # user's current default for any registered scheme.
    capabilities_key = f"Software\\{identity.windows_registry_key}\\Capabilities"
    lines = [
        f'  WriteRegStr HKCU "{capabilities_key}" "ApplicationName" "{identity.app_name}"',
        f'  WriteRegStr HKCU "{capabilities_key}" "ApplicationDescription" "{identity.app_name}"',
        f'  WriteRegStr HKCU "{capabilities_key}" "ApplicationIcon" "$INSTDIR\\{binary_name},0"',
        f'  WriteRegStr HKCU "Software\\RegisteredApplications" "{identity.app_name}" "{capabilities_key}"',
    ]
    for scheme in CONNECTION_URI_SCHEMES:
        prog_id = f"{identity.app_identifier}.{scheme}"
        class_key = f"Software\\Classes\\{prog_id}"
        lines.extend(
            [
                f'  WriteRegStr HKCU "{class_key}" "" "{identity.app_name} {scheme.upper()} URI"',
                f'  WriteRegStr HKCU "{class_key}" "URL Protocol" ""',
                f'  WriteRegStr HKCU "{class_key}\\DefaultIcon" "" "$INSTDIR\\{binary_name},0"',
                rf'  WriteRegStr HKCU "{class_key}\shell\open\command" "" "$\"$INSTDIR\{binary_name}$\" $\"%1$\""',
                f'  WriteRegStr HKCU "{capabilities_key}\\URLAssociations" "{scheme}" "{prog_id}"',
            ]
        )
    oxide_prog_id = f"{identity.app_identifier}.{OXIDE_BUNDLE_EXTENSION}"
    oxide_class_key = f"Software\\Classes\\{oxide_prog_id}"
    oxide_icon = f"$INSTDIR\\resources\\icons\\{OXIDE_DOCUMENT_ICO_NAME},0"
    lines.extend(
        [
            f'  WriteRegStr HKCU "{oxide_class_key}" "" "{identity.app_name} Configuration Archive (.{OXIDE_BUNDLE_EXTENSION})"',
            f'  WriteRegStr HKCU "{oxide_class_key}\\DefaultIcon" "" "{oxide_icon}"',
            rf'  WriteRegStr HKCU "{oxide_class_key}\shell\open\command" "" "$\"$INSTDIR\{binary_name}$\" $\"%1$\""',
            f'  WriteRegStr HKCU "Software\\Classes\\.{OXIDE_BUNDLE_EXTENSION}" "" "{oxide_prog_id}"',
            f'  WriteRegStr HKCU "Software\\Classes\\.{OXIDE_BUNDLE_EXTENSION}" "Content Type" "{OXIDE_BUNDLE_MIME_TYPE}"',
            f'  WriteRegStr HKCU "Software\\Classes\\.{OXIDE_BUNDLE_EXTENSION}\\OpenWithProgids" "{oxide_prog_id}" ""',
            f'  WriteRegStr HKCU "{capabilities_key}\\FileAssociations" ".{OXIDE_BUNDLE_EXTENSION}" "{oxide_prog_id}"',
        ]
    )
    for ext in SESSION_FILE_EXTENSIONS:
        prog_id = f"{identity.app_identifier}.{ext}"
        class_key = f"Software\\Classes\\{prog_id}"
        lines.extend(
            [
                f'  WriteRegStr HKCU "{class_key}" "" "{identity.app_name} Session File (.{ext})"',
                f'  WriteRegStr HKCU "{class_key}\\DefaultIcon" "" "$INSTDIR\\{binary_name},0"',
                rf'  WriteRegStr HKCU "{class_key}\shell\open\command" "" "$\"$INSTDIR\{binary_name}$\" $\"%1$\""',
                f'  WriteRegStr HKCU "{capabilities_key}\\FileAssociations" ".{ext}" "{prog_id}"',
            ]
        )
    # Notify Windows Explorer immediately so newly associated .oxide file icons appear.
    lines.append("  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'")
    return "\n".join(lines)


def windows_protocol_unregistration_script(identity: ReleaseIdentity) -> str:
    lines = [
        f'  DeleteRegValue HKCU "Software\\RegisteredApplications" "{identity.app_name}"'
    ]
    for scheme in CONNECTION_URI_SCHEMES:
        lines.append(
            f'  DeleteRegKey HKCU "Software\\Classes\\{identity.app_identifier}.{scheme}"'
        )
    oxide_prog_id = f"{identity.app_identifier}.{OXIDE_BUNDLE_EXTENSION}"
    lines.extend(
        [
            f'  DeleteRegValue HKCU "Software\\Classes\\.{OXIDE_BUNDLE_EXTENSION}\\OpenWithProgids" "{oxide_prog_id}"',
            f'  DeleteRegKey HKCU "Software\\Classes\\{oxide_prog_id}"',
        ]
    )
    for ext in SESSION_FILE_EXTENSIONS:
        lines.append(
            f'  DeleteRegKey HKCU "Software\\Classes\\{identity.app_identifier}.{ext}"'
        )
    lines.append("  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'")
    return "\n".join(lines)


def windows_installer_languages(identity: ReleaseIdentity) -> str:
    languages = (
        ("en", "English"), ("zh-CN", "SimpChinese"), ("zh-TW", "TradChinese"),
        ("de", "German"), ("es-ES", "Spanish"), ("fr-FR", "French"),
        ("it", "Italian"), ("ja", "Japanese"), ("ko", "Korean"),
        ("pt-BR", "PortugueseBR"), ("vi", "Vietnamese"),
    )
    lines = []
    for locale, language in languages:
        catalog = ROOT_DIR / "crates" / "foundation" / "oxideterm-i18n" / "locales" / locale / "common.json"
        messages = json.loads(catalog.read_text(encoding="utf-8"))["installer"]
        lines.append(f'!insertmacro MUI_LANGUAGE "{language}"')
        for key, name in (
            ("close_running_application", "CloseRunningApplication"),
            ("application_close_failed", "ApplicationCloseFailed"),
        ):
            message = nsis_string(messages[key].replace("{{app}}", identity.app_name))
            message = message.replace("{{path}}", "$INSTDIR")
            lines.append(f'LangString {name} ${{LANG_{language.upper()}}} "{message}"')
    return "\n".join(lines)


def windows_installer_script(
    *,
    binary: Path,
    version: str,
    identity: ReleaseIdentity,
    installer_root: Path,
    installer_path: Path,
    icon_path: Path,
) -> str:
    # The standard NSIS installer mirrors Tauri's current-user install scope.
    # Standalone preview builds leave the standard installation alone.
    # Automatic updates stage payloads first; the helper performs the final
    # replacement after the running app has exited.
    legacy_upgrade_init = ""
    if identity.app_identifier == STANDARD_APP_IDENTIFIER:
        legacy_upgrade_init = rf"""
  ${{If}} $IsOxideUpdate == "0"
  ${{AndIf}} ${{FileExists}} "$LOCALAPPDATA\OxideTerm\oxideterm.exe"
    StrCpy $INSTDIR "$LOCALAPPDATA\OxideTerm"
    StrCpy $IsOxideUpdate "1"
    StrCpy $IsLegacyUpgrade "1"
    SetSilent silent
  ${{EndIf}}"""

    # Windows installed-app surfaces read DisplayIcon from the uninstall entry.
    display_icon_registry_entry = (
        rf'WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\{identity.windows_uninstall_key}" '
        rf'"DisplayIcon" "$\"$INSTDIR\{binary.name}$\",0"'
    )

    # Modern UI replaces the compiler-level Icon directives with its own
    # interface settings, which must be defined before MUI2.nsh is included.
    modern_ui_icon = nsis_path(icon_path)
    protocol_registration = windows_protocol_registration_script(identity, binary.name)
    protocol_unregistration = windows_protocol_unregistration_script(identity)

    return f"""
Unicode true
RequestExecutionLevel user
SetCompressor /SOLID lzma
!define MUI_ICON "{modern_ui_icon}"
!define MUI_UNICON "{modern_ui_icon}"
!include MUI2.nsh
!include FileFunc.nsh
!include LogicLib.nsh

Name "{identity.app_name}"
OutFile "{nsis_path(installer_path)}"
InstallDir "{identity.windows_install_dir}"
InstallDirRegKey HKCU "Software\\{identity.windows_registry_key}" "InstallDir"
BrandingText "{identity.app_name}"
VIProductVersion "{windows_numeric_version(version)}"
VIAddVersionKey /LANG=1033 "ProductName" "{BASE_APP_NAME}"
VIAddVersionKey /LANG=1033 "CompanyName" "AnalyseDeCircuit"
VIAddVersionKey /LANG=1033 "InternalName" "OxideTerm Setup"
VIAddVersionKey /LANG=1033 "OriginalFilename" "{nsis_string(installer_path.name)}"
VIAddVersionKey /LANG=1033 "FileVersion" "{nsis_string(version)}"
VIAddVersionKey /LANG=1033 "FileDescription" "{nsis_string(identity.app_name)} Installer"
VIAddVersionKey /LANG=1033 "LegalCopyright" "Copyright (C) 2026 AnalyseDeCircuit"
VIAddVersionKey /LANG=1033 "ProductVersion" "{nsis_string(version)}"

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
{windows_installer_languages(identity)}

Var IsOxideUpdate
Var IsLegacyUpgrade

Function .onInit
  StrCpy $IsLegacyUpgrade "0"
  ${{GetOptions}} "$CMDLINE" "/{WINDOWS_UPDATE_FLAG}=1" $IsOxideUpdate
  IfErrors check_legacy_install oxide_update_mode
check_legacy_install:
  StrCpy $IsOxideUpdate "0"
{legacy_upgrade_init}
  Return
oxide_update_mode:
  StrCpy $IsOxideUpdate "1"
  SetSilent silent
FunctionEnd

Function EnsureApplicationClosed
  ; Check the selected installation, not unrelated portable or preview copies.
  IfFileExists "$INSTDIR\\{binary.name}" 0 preflight_return
  System::Store "s"
preflight_start:
  StrCpy $5 0
  System::Call 'rstrtmgr::RmStartSession(*i .r0, i 0, w .r1) i .r2'
  StrCmp $2 0 0 preflight_failed
  StrCpy $5 1
  System::Call 'rstrtmgr::RmRegisterResources(i r0, i 1, *w "$INSTDIR\\{binary.name}", i 0, p 0, i 0, p 0) i .r2'
  StrCmp $2 0 0 preflight_failed
  System::Call 'rstrtmgr::RmGetList(i r0, *i .r3, *i 0, p 0, *i .r4) i .r2'
  StrCmp $2 0 preflight_done
  ; ERROR_MORE_DATA with a zero-sized list means there are file owners.
  StrCmp $2 234 0 preflight_failed
  IfSilent preflight_cancel
  MessageBox MB_OKCANCEL|MB_ICONEXCLAMATION|MB_DEFBUTTON2 "$(CloseRunningApplication)" IDCANCEL preflight_cancel
  ; No force flag: allow applications to finish their normal shutdown.
  System::Call 'rstrtmgr::RmShutdown(i r0, i 0, p 0) i .r2'
  StrCmp $2 0 0 preflight_failed
  System::Call 'rstrtmgr::RmGetList(i r0, *i .r3, *i 0, p 0, *i .r4) i .r2'
  StrCmp $2 0 preflight_done preflight_failed

preflight_failed:
  IfSilent preflight_cancel
  MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "$(ApplicationCloseFailed)" IDRETRY preflight_retry
  Goto preflight_cancel
preflight_retry:
  StrCmp $5 1 0 preflight_start
  System::Call 'rstrtmgr::RmEndSession(i r0)'
  Goto preflight_start
preflight_cancel:
  StrCmp $5 1 0 preflight_abort
  System::Call 'rstrtmgr::RmEndSession(i r0)'
preflight_abort:
  SetErrorLevel 2
  Quit
preflight_done:
  System::Call 'rstrtmgr::RmEndSession(i r0)'
  System::Store "l"
preflight_return:
FunctionEnd

Section "Application Files"
  SectionIn RO
  StrCmp $IsOxideUpdate "1" update_install normal_install

normal_install:
  Call EnsureApplicationClosed
  SetOutPath "$INSTDIR"
  SetOverwrite on
  File /r "{nsis_path(installer_root)}\\*"
  WriteUninstaller "$INSTDIR\\Uninstall.exe"
  WriteRegStr HKCU "Software\\{identity.windows_registry_key}" "InstallDir" "$INSTDIR"
  WriteRegStr HKCU "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{identity.windows_uninstall_key}" "DisplayName" "{identity.app_name}"
  WriteRegStr HKCU "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{identity.windows_uninstall_key}" "DisplayVersion" "{nsis_string(version)}"
  WriteRegStr HKCU "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{identity.windows_uninstall_key}" "Publisher" "AnalyseDeCircuit"
  {display_icon_registry_entry}
  WriteRegStr HKCU "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{identity.windows_uninstall_key}" "UninstallString" "$\\"$INSTDIR\\Uninstall.exe$\\""
  Goto install_done

update_install:
  RMDir /r "$INSTDIR\\{WINDOWS_UPDATE_STAGING_DIR}"
  CreateDirectory "$INSTDIR\\{UPDATE_HELPER_DIR}"
  SetOutPath "$INSTDIR\\{UPDATE_HELPER_DIR}"
  SetOverwrite on
  File "{nsis_path(installer_root / UPDATE_HELPER_DIR / (UPDATE_HELPER_BIN + '.exe'))}"
  SetOutPath "$INSTDIR\\{WINDOWS_UPDATE_STAGING_DIR}"
  File /r "{nsis_path(installer_root)}\\*"
  WriteRegStr HKCU "Software\\{identity.windows_registry_key}" "InstallDir" "$INSTDIR"
  WriteRegStr HKCU "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{identity.windows_uninstall_key}" "DisplayName" "{identity.app_name}"
  WriteRegStr HKCU "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{identity.windows_uninstall_key}" "DisplayVersion" "{nsis_string(version)}"
  WriteRegStr HKCU "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{identity.windows_uninstall_key}" "Publisher" "AnalyseDeCircuit"
  {display_icon_registry_entry}
  WriteRegStr HKCU "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{identity.windows_uninstall_key}" "UninstallString" "$\\"$INSTDIR\\Uninstall.exe$\\""
  StrCmp $IsLegacyUpgrade "1" 0 legacy_shortcuts_done
  CreateDirectory "$SMPROGRAMS\\{identity.app_name}"
  CreateShortcut "$SMPROGRAMS\\{identity.app_name}\\{identity.app_name}.lnk" "$INSTDIR\\{binary.name}" "" "$INSTDIR\\resources\\icons\\icon.ico"
  IfFileExists "$DESKTOP\\{identity.app_name}.lnk" 0 legacy_shortcuts_done
  CreateShortcut "$DESKTOP\\{identity.app_name}.lnk" "$INSTDIR\\{binary.name}" "" "$INSTDIR\\resources\\icons\\icon.ico"
legacy_shortcuts_done:
  ; In-app updates launch the helper from the app with its process id.
  StrCmp $IsLegacyUpgrade "1" 0 install_done
  Exec '"$INSTDIR\\{UPDATE_HELPER_DIR}\\{UPDATE_HELPER_BIN}.exe" --install-dir "$INSTDIR" --app-exe "$INSTDIR\\{binary.name}" --launch'

install_done:
{protocol_registration}
SectionEnd

Section "Start Menu Shortcut"
  StrCmp $IsOxideUpdate "1" start_menu_shortcut_done
  CreateDirectory "$SMPROGRAMS\\{identity.app_name}"
  CreateShortcut "$SMPROGRAMS\\{identity.app_name}\\{identity.app_name}.lnk" "$INSTDIR\\{binary.name}" "" "$INSTDIR\\resources\\icons\\icon.ico"
start_menu_shortcut_done:
SectionEnd

Section /o "Desktop Shortcut"
  StrCmp $IsOxideUpdate "1" desktop_shortcut_done
  CreateShortcut "$DESKTOP\\{identity.app_name}.lnk" "$INSTDIR\\{binary.name}" "" "$INSTDIR\\resources\\icons\\icon.ico"
desktop_shortcut_done:
SectionEnd

Section "Uninstall"
  Delete "$DESKTOP\\{identity.app_name}.lnk"
  Delete "$SMPROGRAMS\\{identity.app_name}\\{identity.app_name}.lnk"
  RMDir "$SMPROGRAMS\\{identity.app_name}"
  DeleteRegKey HKCU "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{identity.windows_uninstall_key}"
{protocol_unregistration}
  DeleteRegKey HKCU "Software\\{identity.windows_registry_key}"
  RMDir /r "$INSTDIR"
SectionEnd
""".strip()


def stage_macos_app(
    binary: Path, target: str, version: str, identity: ReleaseIdentity
) -> Path:
    app_dir = DIST_DIR / f"{identity.app_name}.app"
    if app_dir.exists():
        shutil.rmtree(app_dir)

    contents = app_dir / "Contents"
    macos = contents / "MacOS"
    resources = contents / "Resources"
    macos.mkdir(parents=True)
    resources.mkdir(parents=True)

    app_binary = macos / APP_BIN
    shutil.copy2(binary, app_binary)
    make_executable(app_binary)
    shutil.copy2(RESOURCE_DIR / "icons" / "icon.icns", resources / "icon.icns")
    oxide_doc_icns = RESOURCE_DIR / "icons" / OXIDE_DOCUMENT_ICNS_NAME
    if oxide_doc_icns.is_file():
        shutil.copy2(oxide_doc_icns, resources / OXIDE_DOCUMENT_ICNS_NAME)
    copy_runtime_resources(resources, target)
    copy_release_documents(resources / "licenses")
    write_package_version(resources / "licenses", version)

    plist = build_macos_info_plist(version, identity)
    with (contents / "Info.plist").open("wb") as file:
        plistlib.dump(plist, file)

    sign_macos_app_bundle(app_dir)
    return app_dir


def create_macos_distribution(
    binary: Path, update_helper: Path, target: str, version: str,
    label: str, identity: ReleaseIdentity,
) -> None:
    notary_options = macos_notary_options()
    if notary_options is not None:
        require_tool("hdiutil")

    portable_dir = stage_portable_package(binary, update_helper, target, version, label)
    app_dir = stage_macos_app(binary, target, version, identity)
    artifact_prefix = f"OxideTerm_{version}_{label}"

    if notary_options is not None or shutil.which("hdiutil"):
        dmg_root = DIST_DIR / f"dmg-{label}"
        if dmg_root.exists():
            shutil.rmtree(dmg_root)
        dmg_root.mkdir()
        ditto = require_tool("ditto")
        run([ditto, str(app_dir), str(dmg_root / app_dir.name)])
        (dmg_root / "Applications").symlink_to("/Applications")
        copy_macos_unsigned_install_notice(dmg_root, identity)
        dmg_path = DIST_DIR / f"{artifact_prefix}.dmg"
        create_macos_dmg(dmg_root, dmg_path, identity)
        shutil.rmtree(dmg_root)
        if macos_signing_identity() != "-":
            sign_macos_path(dmg_path)
            verify_macos_signature(dmg_path)
        if notary_options is not None:
            notarize_macos_distribution(app_dir, dmg_path, portable_dir, notary_options)

    zip_macos_app_bundle(app_dir, DIST_DIR / f"{artifact_prefix}.app.zip")
    if identity.channel == "stable":
        # OxideTerm 1.x uses Tauri's app.tar.gz installer contract.
        archive_macos_tauri_bundle(app_dir, DIST_DIR / f"{artifact_prefix}.app.tar.gz")
    shutil.rmtree(app_dir)
    archive_portable_package(portable_dir, target)


def linux_deb_arch(target: str) -> str:
    mapping = {
        "x86_64-unknown-linux-gnu": "amd64",
        "aarch64-unknown-linux-gnu": "arm64",
        "loongarch64-unknown-linux-gnu": "loong64",
        "riscv64gc-unknown-linux-gnu": "riscv64",
    }
    if target not in mapping:
        raise RuntimeError(f"unsupported Linux deb target: {target}")
    return mapping[target]


def linux_rpm_arch(target: str) -> str:
    """Map Rust Linux targets to RPM architecture names."""
    mapping = {
        "x86_64-unknown-linux-gnu": "x86_64",
        "aarch64-unknown-linux-gnu": "aarch64",
        "loongarch64-unknown-linux-gnu": "loongarch64",
        "riscv64gc-unknown-linux-gnu": "riscv64",
    }
    if target not in mapping:
        raise RuntimeError(f"unsupported Linux rpm target: {target}")
    return mapping[target]


def linux_rpm_version_release(version: str) -> tuple[str, str]:
    """Convert SemVer prereleases into RPM's Version and Release fields."""
    if "-" not in version:
        return version, "1"
    upstream, prerelease = version.split("-", 1)
    normalized_prerelease = "".join(
        character if character.isalnum() else "." for character in prerelease
    ).strip(".")
    return upstream, f"0.{normalized_prerelease or 'preview'}"


def parse_dpkg_shlibdeps_output(output: str) -> str:
    """Extract the dependency expression emitted by dpkg-shlibdeps."""
    prefix = "shlibs:Depends="
    for line in output.splitlines():
        if line.startswith(prefix):
            dependencies = line[len(prefix) :].strip()
            if dependencies:
                return dependencies
    raise RuntimeError("dpkg-shlibdeps did not report shlibs:Depends")


def linux_gnu_multiarch_triplet(target: str) -> str:
    """Map Rust Linux GNU targets to Debian multiarch library directory names."""
    mapping = {
        "x86_64-unknown-linux-gnu": "x86_64-linux-gnu",
        "aarch64-unknown-linux-gnu": "aarch64-linux-gnu",
        "loongarch64-unknown-linux-gnu": "loongarch64-linux-gnu",
        "riscv64gc-unknown-linux-gnu": "riscv64-linux-gnu",
    }
    if target not in mapping:
        raise RuntimeError(f"unsupported Linux GNU target: {target}")
    return mapping[target]


def linux_deb_dependencies(
    binaries: Path | Sequence[Path], scratch_dir: Path, target: str | None = None
) -> str:
    """Resolve Debian runtime dependencies from all packaged executables."""
    binary_list = [binaries] if isinstance(binaries, Path) else list(binaries)
    if not binary_list:
        raise RuntimeError("at least one executable is required for dpkg-shlibdeps")
    dpkg_shlibdeps = require_tool("dpkg-shlibdeps")
    debian_dir = scratch_dir / "debian"
    debian_dir.mkdir(parents=True, exist_ok=True)
    (debian_dir / "control").write_text(
        "Source: oxideterm\nPackage: oxideterm\nArchitecture: any\nDescription: OxideTerm\n",
        encoding="utf-8",
    )
    command = [dpkg_shlibdeps, "-O"]
    env = os.environ.copy()
    if target and target != host_triple():
        env["DEB_HOST_ARCH"] = linux_deb_arch(target)
        multiarch_dir = Path("/usr/lib") / linux_gnu_multiarch_triplet(target)
        if multiarch_dir.is_dir():
            command.append(f"-l{multiarch_dir}")
    for binary in binary_list:
        command.extend(["-e", str(binary)])
    output = subprocess.check_output(
        command,
        cwd=scratch_dir,
        env=env,
        text=True,
    )
    return parse_dpkg_shlibdeps_output(output)


def linux_deb_recommends() -> str:
    """Declare optional graphics loaders and media plugins for Debian packages."""
    return ", ".join((*LINUX_DEB_GRAPHICS_RECOMMENDS, *LINUX_DEB_MEDIA_RECOMMENDS))


def linux_rpm_recommends() -> str:
    """Declare optional graphics loaders and media plugins for RPM packages."""
    return "\n".join(
        f"Recommends: {package_name}"
        for package_name in (*LINUX_RPM_GRAPHICS_RECOMMENDS, *LINUX_RPM_MEDIA_RECOMMENDS)
    )


def linux_deb_version(version: str) -> str:
    # Debian treats '-' as the Debian revision separator. Preview semver tags
    # use '-' inside the upstream version, so store them as '~' for valid
    # package metadata while keeping release asset filenames unchanged.
    return version.replace("-", "~")


def windows_numeric_version(version: str) -> str:
    """Convert SemVer to the four numeric fields required by NSIS version info."""
    core = version.partition("+")[0].partition("-")[0]
    components = core.split(".")
    if len(components) != 3 or any(not part.isdigit() for part in components):
        raise RuntimeError(f"Windows package version is not SemVer: {version}")
    numeric = [int(part) for part in components] + [0]
    if any(part > 65535 for part in numeric):
        raise RuntimeError(f"Windows package version component exceeds 65535: {version}")
    return ".".join(str(part) for part in numeric)


def linux_appimage_arch(target: str) -> str:
    mapping = {
        "x86_64-unknown-linux-gnu": "x86_64",
        "aarch64-unknown-linux-gnu": "aarch64",
    }
    if target not in mapping:
        raise RuntimeError(f"unsupported Linux AppImage target: {target}")
    return mapping[target]


def linux_supports_appimage(target: str) -> bool:
    return target in {"x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu"}


def write_linux_desktop_file(path: Path, identity: ReleaseIdentity, exec_value: str) -> None:
    # Standalone preview packages must not overwrite the standard desktop entry.
    path.write_text(
        "\n".join(
            [
                "[Desktop Entry]",
                "Type=Application",
                f"Name={identity.app_name}",
                f"Exec={exec_value} %u",
                f"Icon={identity.linux_desktop_id}",
                f"StartupWMClass={identity.linux_desktop_id}",
                "Terminal=false",
                "Categories=Development;TerminalEmulator;Network;",
                "MimeType="
                + ";".join(
                    [
                        *(f"x-scheme-handler/{scheme}" for scheme in CONNECTION_URI_SCHEMES),
                        OXIDE_BUNDLE_MIME_TYPE,
                    ]
                )
                + ";",
                # On X11, Ubuntu Dock can miss focus while waiting for startup notification.
                "StartupNotify=false",
                "Actions=safe-render;",
                "",
                "[Desktop Action safe-render]",
                "Name=Launch in Safe Render Mode (OpenGL / X11)",
                "Name[zh_CN]=以安全渲染模式启动（OpenGL / X11）",
                "Name[zh_TW]=以安全渲染模式啟動（OpenGL / X11）",
                f"Exec={exec_value} --safe-render %u",
                "",
            ]
        ),
        encoding="utf-8",
    )


def install_linux_app_icon(directory: Path, source: Path, identity: ReleaseIdentity) -> None:
    # Both Wayland app-ID lookups and existing launchers must resolve in the same theme.
    icon = directory / f"{identity.linux_desktop_id}.png"
    shutil.copyfile(source, icon)
    alias = directory / f"{identity.linux_icon_name}.png"
    if alias != icon:
        alias.unlink(missing_ok=True)
        alias.symlink_to(icon.name)


def copy_linux_icons(root: Path, identity: ReleaseIdentity) -> None:
    icon_sources = {
        "32x32": "32x32.png",
        "64x64": "64x64.png",
        "128x128": "128x128.png",
        "256x256": "128x128@2x.png",
        LINUX_LARGE_ICON_SIZE: "icon.png",
    }
    for size, source_name in icon_sources.items():
        icon_dir = root / LINUX_HICOLOR_DIR / size / "apps"
        icon_dir.mkdir(parents=True, exist_ok=True)
        install_linux_app_icon(icon_dir, RESOURCE_DIR / "icons" / source_name, identity)
    doc_icon_sources = {
        "32x32": "oxide-document-32.png",
        "64x64": "oxide-document-64.png",
        "128x128": "oxide-document-128.png",
        "256x256": "oxide-document-256.png",
    }
    for size, source_name in doc_icon_sources.items():
        src = RESOURCE_DIR / "icons" / source_name
        if src.is_file():
            mime_icon_dir = root / LINUX_HICOLOR_DIR / size / "mimetypes"
            mime_icon_dir.mkdir(parents=True, exist_ok=True)
            shutil.copy2(src, mime_icon_dir / f"{OXIDE_BUNDLE_ICON_NAME}.png")
    mime_packages_dir = root / "usr" / "share" / "mime" / "packages"
    mime_packages_dir.mkdir(parents=True, exist_ok=True)
    (mime_packages_dir / f"{identity.linux_package_name}-oxide.xml").write_text(
        "\n".join(
            [
                '<?xml version="1.0" encoding="UTF-8"?>',
                '<mime-info xmlns="http://www.freedesktop.org/standards/shared-mime-info">',
                f'  <mime-type type="{OXIDE_BUNDLE_MIME_TYPE}">',
                "    <comment>OxideTerm Configuration Archive</comment>",
                '    <comment xml:lang="zh_CN">OxideTerm 配置归档</comment>',
                '    <comment xml:lang="zh_TW">OxideTerm 設定封存檔</comment>',
                f'    <icon name="{OXIDE_BUNDLE_ICON_NAME}"/>',
                f'    <glob pattern="*.{OXIDE_BUNDLE_EXTENSION}"/>',
                "  </mime-type>",
                "</mime-info>",
                "",
            ]
        ),
        encoding="utf-8",
    )


def finalize_linux_permissions(root: Path) -> None:
    # A private build umask must not make root-owned launchers or assets unreadable.
    for directory, _, files in os.walk(root):
        parent = Path(directory)
        if stat.S_IMODE(parent.stat().st_mode) != 0o755:
            parent.chmod(0o755)
        for name in files:
            path = parent / name
            mode = path.lstat().st_mode
            if stat.S_ISREG(mode):
                permissions = 0o755 if mode & 0o111 else 0o644
                if stat.S_IMODE(mode) != permissions:
                    path.chmod(permissions)


def write_deb_postinst(control_dir: Path) -> None:
    # Minimal desktops may not have the hicolor trigger or the GTK cache utility.
    script = control_dir / "postinst"
    script.write_text(
        """#!/bin/sh
set -e
if [ "$1" = configure ] && command -v gtk-update-icon-cache >/dev/null 2>&1; then
    if ! gtk-update-icon-cache -q -f -t /usr/share/icons/hicolor; then
        echo "OxideTerm: could not refresh the hicolor icon cache" >&2
    fi
fi
""",
        encoding="utf-8",
    )
    script.chmod(0o755)


def linux_dynamic_libraries(binary: Path) -> dict[str, Path]:
    result = subprocess.run(
        ["ldd", str(binary)],
        cwd=ROOT_DIR,
        check=True,
        capture_output=True,
        text=True,
        env={**os.environ, "LC_ALL": "C"},
    )
    libraries = {}
    for line in result.stdout.splitlines():
        mapping = line.strip().split(" => ", 1)
        if len(mapping) != 2:
            continue
        name, resolved = mapping
        if resolved.strip() == "not found":
            raise RuntimeError(f"Unresolved runtime dependency {name} in {binary}")
        path_text = resolved.split(" ", 1)[0]
        path = Path(path_text)
        if path.is_file():
            libraries[name] = path
    return libraries


def copy_linux_appimage_kerberos_libraries(binary: Path, appdir: Path) -> None:
    """Bundle the non-glibc Kerberos closure needed before the auth UI can open."""
    binary_libraries = linux_dynamic_libraries(binary)
    pending = [
        (name, path)
        for name, path in binary_libraries.items()
        if name.startswith(("libgssapi_krb5.so", "libgssapi.so"))
    ]
    if not pending:
        raise RuntimeError("OxideTerm binary does not expose its Kerberos runtime dependency")

    libraries: dict[str, Path] = {}
    while pending:
        name, path = pending.pop()
        if name in libraries or name.startswith(LINUX_APPIMAGE_SYSTEM_LIBRARY_PREFIXES):
            continue
        libraries[name] = path
        pending.extend(linux_dynamic_libraries(path).items())

    library_dir = appdir / "usr" / "lib"
    library_dir.mkdir(parents=True, exist_ok=True)
    for name, path in sorted(libraries.items()):
        shutil.copy2(path, library_dir / name)


def linux_gstreamer_plugin_scanner() -> Path:
    scanner_dir = subprocess.run(
        [require_tool("pkg-config"), "--variable=pluginscannerdir", "gstreamer-1.0"],
        check=True, capture_output=True, text=True,
    ).stdout.strip()
    scanner = Path(scanner_dir) / "gst-plugin-scanner"
    if scanner_dir and scanner.is_file():
        return scanner

    # Ubuntu's multiarch helper directory can differ from the path in GStreamer's .pc file.
    # Query the installed package instead of guessing an architecture-specific lib directory.
    listing = subprocess.run(
        [require_tool("dpkg-query"), "-L", "libgstreamer1.0-0"],
        check=True, capture_output=True, text=True,
    ).stdout
    scanners = {
        Path(line) for line in listing.splitlines()
        if Path(line).name == "gst-plugin-scanner" and Path(line).is_file()
    }
    if len(scanners) != 1:
        raise RuntimeError("GStreamer plugin scanner could not be uniquely located in libgstreamer1.0-0")
    return scanners.pop()


def copy_linux_appimage_media_runtime(binary: Path, appdir: Path) -> None:
    """Bundle the selected GStreamer plugins, scanner and their complete ELF closure."""
    inspect = require_tool("gst-inspect-1.0")
    plugin_files: set[Path] = set()
    for factory in LINUX_MEDIA_FACTORIES:
        result = subprocess.run(
            [inspect, factory], check=True, capture_output=True, text=True,
            env={**os.environ, "LC_ALL": "C"},
        )
        filenames = [line.split("Filename", 1)[1].strip() for line in result.stdout.splitlines()
                     if line.strip().startswith("Filename")]
        if len(filenames) != 1 or not Path(filenames[0]).is_file():
            raise RuntimeError(f"GStreamer factory {factory} does not expose one plugin file")
        plugin_files.add(Path(filenames[0]).resolve())

    scanner = linux_gstreamer_plugin_scanner()
    plugin_dir = appdir / "usr" / "lib" / "gstreamer-1.0"
    plugin_dir.mkdir(parents=True, exist_ok=True)
    scanner_destination = appdir / "usr" / "libexec" / "gst-plugin-scanner"
    scanner_destination.parent.mkdir(parents=True, exist_ok=True)
    shutil.copy2(scanner, scanner_destination)
    make_executable(scanner_destination)
    for plugin in sorted(plugin_files):
        shutil.copy2(plugin, plugin_dir / plugin.name)

    libraries: dict[str, Path] = {}
    pending = [dependency for source in [binary, scanner, *plugin_files]
               for dependency in linux_dynamic_libraries(source).items()]
    while pending:
        name, source = pending.pop()
        if name in libraries or name.startswith(LINUX_APPIMAGE_SYSTEM_LIBRARY_PREFIXES):
            continue
        libraries[name] = source
        pending.extend(linux_dynamic_libraries(source).items())
    library_dir = appdir / "usr" / "lib"
    library_dir.mkdir(parents=True, exist_ok=True)
    for name, source in sorted(libraries.items()):
        shutil.copy2(source, library_dir / name)

    licenses = appdir / "usr" / "share" / "doc" / "gstreamer-runtime"
    licenses.mkdir(parents=True, exist_ok=True)
    owners: set[str] = set()
    for source in [scanner, *plugin_files, *libraries.values()]:
        # Ubuntu's merged /usr layout can use either spelling in the dpkg database.
        candidates = [source, source.resolve()]
        if str(source).startswith("/usr/lib/"):
            candidates.append(Path(str(source).removeprefix("/usr")))
        owner = None
        for candidate in candidates:
            result = subprocess.run(["dpkg-query", "-S", str(candidate)], capture_output=True, text=True)
            if result.returncode == 0:
                owner = result.stdout.split(": ", 1)[0].split(", ", 1)[0]
                break
        if not owner:
            raise RuntimeError(f"No package license owner found for {source}")
        owners.add(owner.split(":", 1)[0])
    for owner in sorted(owners):
        copyright_file = Path("/usr/share/doc") / owner / "copyright"
        if not copyright_file.is_file():
            raise RuntimeError(f"Missing redistribution license material for {owner}")
        shutil.copy2(copyright_file, licenses / f"{owner}.copyright")
    (licenses / "README.txt").write_text(
        "GStreamer plugins and their runtime dependencies are included for native media decoding.\n"
        "Package copyright files identify their authors, source distributions and licenses.\n",
        encoding="utf-8",
    )
    shutil.copytree("/usr/share/common-licenses", licenses / "common-licenses", dirs_exist_ok=True)


def create_linux_appimage(
    binary: Path, target: str, version: str, label: str, identity: ReleaseIdentity
) -> None:
    appimagetool = shutil.which("appimagetool")
    if not appimagetool:
        raise RuntimeError("appimagetool not found; install AppImage tooling before packaging Linux")

    appdir = DIST_DIR / f"appimage-{label}"
    if appdir.exists():
        shutil.rmtree(appdir)

    usr_bin = appdir / "usr" / "bin"
    usr_bin.mkdir(parents=True)
    app_binary = usr_bin / APP_BIN
    shutil.copy2(binary, app_binary)
    make_executable(app_binary)
    copy_linux_appimage_kerberos_libraries(app_binary, appdir)
    copy_linux_appimage_media_runtime(app_binary, appdir)
    copy_runtime_resources(usr_bin / "resources", target)
    document_root = appdir / "usr" / "share" / "doc" / identity.linux_package_name
    copy_release_documents(document_root)
    write_package_version(document_root, version)

    applications_dir = appdir / "usr" / "share" / "applications"
    applications_dir.mkdir(parents=True)
    desktop_name = f"{identity.linux_desktop_id}.desktop"
    write_linux_desktop_file(applications_dir / desktop_name, identity, APP_BIN)
    shutil.copy2(applications_dir / desktop_name, appdir / desktop_name)

    install_linux_app_icon(appdir, RESOURCE_DIR / "icons" / "icon.png", identity)
    copy_linux_icons(appdir, identity)

    apprun = appdir / "AppRun"
    # AppImage launches from a mounted runtime, so resources must stay adjacent
    # to the binary under usr/bin for the native resource resolvers.
    apprun.write_text(
        "\n".join(
            [
                "#!/bin/sh",
                'APPDIR="${APPDIR:-$(dirname "$(readlink -f "$0")")}"',
                'export LD_LIBRARY_PATH="$APPDIR/usr/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"',
                'export GST_PLUGIN_PATH="" GST_PLUGIN_PATH_1_0=""',
                'export GST_PLUGIN_SYSTEM_PATH="$APPDIR/usr/lib/gstreamer-1.0"',
                'export GST_PLUGIN_SYSTEM_PATH_1_0="$APPDIR/usr/lib/gstreamer-1.0"',
                'export GST_PLUGIN_SCANNER="$APPDIR/usr/libexec/gst-plugin-scanner"',
                'export GST_PLUGIN_SCANNER_1_0="$APPDIR/usr/libexec/gst-plugin-scanner"',
                'export GST_REGISTRY_1_0="${XDG_CACHE_HOME:-$HOME/.cache}/oxideterm/gstreamer-appimage.bin"',
                f'exec "$APPDIR/usr/bin/{APP_BIN}" "$@"',
                "",
            ]
        ),
        encoding="utf-8",
    )
    make_executable(apprun)
    finalize_linux_permissions(appdir)

    output = DIST_DIR / f"OxideTerm_{version}_{label}.AppImage"
    env = os.environ.copy()
    env["ARCH"] = linux_appimage_arch(target)
    env.setdefault("APPIMAGE_EXTRACT_AND_RUN", "1")
    run([appimagetool, str(appdir), str(output)], env=env)
    shutil.rmtree(appdir)


def create_linux_deb(
    binary: Path, target: str, version: str, label: str, identity: ReleaseIdentity
) -> None:
    if not shutil.which("dpkg-deb"):
        raise RuntimeError("dpkg-deb not found; install dpkg before packaging Linux deb")

    deb_root = DIST_DIR / f"deb-{label}"
    if deb_root.exists():
        shutil.rmtree(deb_root)

    app_root = deb_root / "opt" / identity.linux_install_dir
    app_root.mkdir(parents=True)
    app_binary = app_root / APP_BIN
    shutil.copy2(binary, app_binary)
    make_executable(app_binary)
    copy_runtime_resources(app_root / "resources", target)
    copy_release_documents(app_root)
    write_package_version(app_root, version)
    (app_root / LINUX_PACKAGE_KIND_FILENAME).write_text("deb\n", encoding="utf-8")
    document_root = deb_root / "usr" / "share" / "doc" / identity.linux_package_name
    copy_release_documents(document_root)
    write_package_version(document_root, version)

    applications_dir = deb_root / "usr" / "share" / "applications"
    applications_dir.mkdir(parents=True)
    write_linux_desktop_file(
        applications_dir / f"{identity.linux_desktop_id}.desktop",
        identity,
        f"/opt/{identity.linux_install_dir}/{APP_BIN}",
    )
    copy_linux_icons(deb_root, identity)
    # Qt may keep a stale hicolor index across installation. Its unthemed
    # search runs after theme lookup, so user themes still take precedence.
    pixmaps = deb_root / "usr/share/pixmaps"
    pixmaps.mkdir(parents=True, exist_ok=True)
    icon_dir = deb_root / LINUX_HICOLOR_DIR / LINUX_LARGE_ICON_SIZE / "apps"
    icon = icon_dir / f"{identity.linux_desktop_id}.png"
    (pixmaps / icon.name).symlink_to(os.path.relpath(icon, pixmaps))

    control_dir = deb_root / "DEBIAN"
    control_dir.mkdir(parents=True)
    shlibdeps_dir = deb_root / "shlibdeps"
    deb_binaries = [app_binary]
    cli_binary = app_root / "resources" / "cli-bin" / target / "oxideterm"
    if cli_binary.is_file():
        deb_binaries.append(cli_binary)
    dependencies = linux_deb_dependencies(deb_binaries, shlibdeps_dir, target)
    shutil.rmtree(shlibdeps_dir)
    control = f"""Package: {identity.linux_package_name}
Version: {linux_deb_version(version)}
Section: utils
Priority: optional
Architecture: {linux_deb_arch(target)}
Maintainer: AnalyseDeCircuit <noreply@oxideterm.app>
Depends: {dependencies}
Recommends: {linux_deb_recommends()}
Description: OxideTerm native SSH workspace
 Local-first SSH workspace with terminal, SFTP, port forwarding, and AI context.
"""
    (control_dir / "control").write_text(control, encoding="utf-8")
    write_deb_postinst(control_dir)
    finalize_linux_permissions(deb_root)

    output = DIST_DIR / f"OxideTerm_{version}_{label}.deb"
    run(["dpkg-deb", "--build", "--root-owner-group", str(deb_root), str(output)])
    shutil.rmtree(deb_root)


def create_linux_rpm(
    binary: Path, target: str, version: str, label: str, identity: ReleaseIdentity
) -> None:
    """Build an installable RPM with the same /opt layout as the Debian package."""
    rpmbuild = require_tool("rpmbuild")
    rpm_root = DIST_DIR / f"rpm-{label}"
    top_dir = rpm_root / "rpmbuild"
    payload_root = rpm_root / "payload"
    for directory in ("BUILD", "BUILDROOT", "RPMS", "SOURCES", "SPECS", "SRPMS"):
        (top_dir / directory).mkdir(parents=True, exist_ok=True)

    app_root = payload_root / "opt" / identity.linux_install_dir
    app_root.mkdir(parents=True)
    app_binary = app_root / APP_BIN
    shutil.copy2(binary, app_binary)
    make_executable(app_binary)
    copy_runtime_resources(app_root / "resources", target)
    copy_release_documents(app_root)
    write_package_version(app_root, version)
    (app_root / LINUX_PACKAGE_KIND_FILENAME).write_text("rpm\n", encoding="utf-8")

    document_root = payload_root / "usr" / "share" / "doc" / identity.linux_package_name
    copy_release_documents(document_root)
    write_package_version(document_root, version)
    applications_dir = payload_root / "usr" / "share" / "applications"
    applications_dir.mkdir(parents=True)
    write_linux_desktop_file(
        applications_dir / f"{identity.linux_desktop_id}.desktop",
        identity,
        f"/opt/{identity.linux_install_dir}/{APP_BIN}",
    )
    copy_linux_icons(payload_root, identity)
    finalize_linux_permissions(payload_root)

    rpm_version, rpm_release = linux_rpm_version_release(version)
    payload_path = str(payload_root.resolve()).replace("%", "%%")
    build_arch_line = (
        f"BuildArch: {linux_rpm_arch(target)}\n" if target == host_triple() else ""
    )
    has_mime_icons = any(
        (payload_root / "usr" / "share" / "icons" / "hicolor").glob(
            f"*/mimetypes/{OXIDE_BUNDLE_ICON_NAME}.png"
        )
    )
    mime_icon_files_line = (
        f"/usr/share/icons/hicolor/*/mimetypes/{OXIDE_BUNDLE_ICON_NAME}.png\n"
        if has_mime_icons
        else ""
    )
    spec = f"""Name: {identity.linux_package_name}
Version: {rpm_version}
Release: {rpm_release}
Summary: OxideTerm SSH workspace
License: GPL-3.0-only
URL: https://oxideterm.app
{build_arch_line}{linux_rpm_recommends()}

%description
Local-first SSH workspace with terminal, SFTP, port forwarding, and AI context.

%install
rm -rf %{{buildroot}}
mkdir -p %{{buildroot}}
cp -a \"{payload_path}/.\" %{{buildroot}}/

%files
/opt/{identity.linux_install_dir}
/usr/share/applications/{identity.linux_desktop_id}.desktop
/usr/share/icons/hicolor/*/apps/{identity.linux_desktop_id}.png
/usr/share/icons/hicolor/*/apps/{identity.linux_icon_name}.png
{mime_icon_files_line}/usr/share/mime/packages/{identity.linux_package_name}-oxide.xml
/usr/share/doc/{identity.linux_package_name}
"""
    spec_path = top_dir / "SPECS" / f"{identity.linux_package_name}.spec"
    spec_path.write_text(spec, encoding="utf-8")
    rpm_command = [
        rpmbuild,
        "--define",
        f"_topdir {top_dir.resolve()}",
        "--define",
        "_build_id_links none",
        "--define",
        "debug_package %{nil}",
    ]
    if target != host_triple():
        rpm_command.extend(["--target", f"{linux_rpm_arch(target)}-linux"])
    rpm_command.extend(["-bb", str(spec_path)])
    run(rpm_command)

    built = list((top_dir / "RPMS" / linux_rpm_arch(target)).glob("*.rpm"))
    if len(built) != 1:
        raise RuntimeError(f"expected one RPM artifact, found {len(built)}")
    shutil.copy2(built[0], DIST_DIR / f"OxideTerm_{version}_{label}.rpm")
    shutil.rmtree(rpm_root)


def main() -> None:
    target_was_explicit = len(sys.argv) > 1 and sys.argv[1] != ""
    target = sys.argv[1] if target_was_explicit else host_triple()
    raw_version = raw_release_version()
    version = normalized_version(raw_version)
    validate_release_version(raw_version, version)
    identity = release_identity(raw_version, version)
    label = target_label(target)

    os.environ.setdefault("CLANG_MODULE_CACHE_PATH", str(ROOT_DIR / "target" / "clang-module-cache"))
    Path(os.environ["CLANG_MODULE_CACHE_PATH"]).mkdir(parents=True, exist_ok=True)

    if DIST_DIR.exists():
        shutil.rmtree(DIST_DIR)
    DIST_DIR.mkdir()

    print(
        f"==> Packaging {identity.app_name} {version} ({identity.channel}) for {target}",
        flush=True,
    )
    app_binary, update_helper = build_release_binaries(target, target_was_explicit)
    if "windows" in target:
        sign_windows_file(app_binary)
        sign_windows_file(update_helper)
        create_windows_installer(app_binary, update_helper, target, version, label, identity)
    if "apple-darwin" in target:
        create_macos_distribution(app_binary, update_helper, target, version, label, identity)
    else:
        create_portable_package(app_binary, update_helper, target, version, label)
    if "linux" in target:
        if linux_supports_appimage(target):
            create_linux_appimage(app_binary, target, version, label, identity)
        create_linux_deb(app_binary, target, version, label, identity)
        create_linux_rpm(app_binary, target, version, label, identity)

    print("==> Package artifacts", flush=True)
    for path in sorted(DIST_DIR.iterdir()):
        if path.is_file():
            print(path)


if __name__ == "__main__":
    main()
