#!/usr/bin/env python3
"""Generate third-party Rust dependency notices from cargo-deny output."""

from __future__ import annotations

import argparse
import json
import subprocess
from collections import Counter
from dataclasses import dataclass
from datetime import datetime, timezone
from pathlib import Path


PERMISSIVE_LICENSES = {
    "MIT",
    "Apache-2.0",
    "BSD-1-Clause",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "ISC",
    "0BSD",
    "Zlib",
    "Unlicense",
    "CC0-1.0",
    "MIT-0",
}

VENDORED_WORKSPACE_PACKAGES = {
    "gpui",
    "gpui_platform_apple",
    "gpui_renderer_d3d11",
    "gpui_platform_linux",
    "gpui_platform_macos",
    "gpui_platform_web",
    "gpui_renderer_wgpu",
    "gpui_platform_windows",
    "suppaftp",
    "zed-xim-ctext",
    "zed-xim-parser",
    "zed-xim",
}
ALACRITTY_TERMINAL_REVISION = "94e7c8874e526b1e67b349d9ba30ddf81669119e"
MICROSOFT_TERMINAL_REVISION = "1283c0f5b99a2961673249fa77c6b986efb5086c"


@dataclass(frozen=True)
class CrateNotice:
    name: str
    version: str
    source: str
    licenses: tuple[str, ...]


@dataclass(frozen=True)
class BundledAssetNotice:
    name: str
    license_name: str
    license_file: str
    file_count: int


@dataclass(frozen=True)
class AdaptedSourceNotice:
    component: str
    source_revision: str
    license_name: str
    license_file: str


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description="Generate THIRD_PARTY_NOTICES.md from cargo deny license data.",
    )
    parser.add_argument("--cwd", default=".", help="Cargo project directory to inspect.")
    parser.add_argument("--output", default="THIRD_PARTY_NOTICES.md", help="Output file path relative to --cwd.")
    parser.add_argument("--title", default="Third-Party Notices", help="Markdown title.")
    parser.add_argument("--exclude-name", action="append", default=[], help="Crate name to exclude.")
    parser.add_argument("--exclude-prefix", action="append", default=[], help="Crate name prefix to exclude.")
    parser.add_argument(
        "--check",
        action="store_true",
        help="Verify the existing output is current without rewriting it.",
    )
    return parser.parse_args()


def cargo_deny_license_data(cwd: Path) -> dict[str, dict[str, list[str]]]:
    # cargo-deny already understands SPDX metadata and workspace resolution, so
    # keep this script as formatting glue instead of reimplementing license logic.
    completed = subprocess.run(
        ["cargo", "deny", "list", "-f", "json", "-l", "crate"],
        cwd=cwd,
        check=True,
        text=True,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
    )
    return json.loads(completed.stdout)


def workspace_package_names(cwd: Path) -> set[str]:
    # `cargo deny list` includes local workspace packages. Third-party notices
    # should describe external/vendor obligations, not OxideTerm's own GPL
    # crates. Keep vendored workspace packages such as GPUI:
    # those are local paths, but still third-party attribution obligations.
    completed = subprocess.run(
        ["cargo", "metadata", "--no-deps", "--format-version", "1"],
        cwd=cwd,
        check=True,
        text=True,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
    )
    metadata = json.loads(completed.stdout)
    workspace_members = set(metadata.get("workspace_members") or [])
    return {
        package.get("name", "")
        for package in metadata.get("packages", [])
        if package.get("id") in workspace_members and package.get("name")
        and package.get("name") not in VENDORED_WORKSPACE_PACKAGES
    }


def parse_cargo_deny_key(key: str) -> tuple[str, str, str]:
    parts = key.split(" ")
    name = parts[0] if parts else key
    version = parts[1] if len(parts) > 1 else ""
    source = " ".join(parts[2:]) if len(parts) > 2 else ""
    return name, version, source


def normalize_source_url(name: str, source: str) -> str:
    """Convert registry index URLs to crates.io links so readers can find the crate."""
    if source.startswith("registry+https://github.com/rust-lang/crates.io-index"):
        return f"https://crates.io/crates/{name}"
    if source.startswith("registry+"):
        return source.removeprefix("registry+")
    if source.startswith("git+"):
        return source.removeprefix("git+")
    return source


def is_excluded(crate: CrateNotice, exclude_names: set[str], exclude_prefixes: list[str]) -> bool:
    return crate.name in exclude_names or any(crate.name.startswith(prefix) for prefix in exclude_prefixes)


def is_copyleft(license_name: str) -> bool:
    normalized = license_name.upper()
    return normalized.startswith("GPL-") or normalized.startswith("AGPL-") or normalized.startswith("LGPL-")


def has_permissive_option(crate: CrateNotice) -> bool:
    return any(license_name in PERMISSIVE_LICENSES for license_name in crate.licenses)


def table_cell(value: object) -> str:
    return str(value or "").replace("|", "\\|").replace("\n", " ")


def crate_table(crates: list[CrateNotice]) -> str:
    lines = ["| Crate | Version | Licenses | Source |", "|---|---:|---|---|"]
    for crate in crates:
        lines.append(
            f"| {table_cell(crate.name)} | {table_cell(crate.version)} | "
            f"{table_cell(', '.join(crate.licenses))} | {table_cell(crate.source)} |"
        )
    return "\n".join(lines) + "\n\n"


def bundled_asset_notices(cwd: Path) -> list[BundledAssetNotice]:
    # The native app embeds raw and precompressed terminal font subsets. Keep asset
    # notices here so binary distributions do not omit their attribution.
    fonts_dir = cwd / "crates" / "app" / "oxideterm-gpui-app" / "resources" / "fonts"
    candidates = [
        (
            "JetBrains Mono Subset",
            "SIL Open Font License 1.1",
            fonts_dir / "JetBrainsMono" / "OFL.txt",
            fonts_dir / "JetBrainsMono",
        ),
        (
            "Meslo Nerd Font Subset",
            "Apache License 2.0",
            fonts_dir / "Meslo" / "LICENSE.txt",
            fonts_dir / "Meslo",
        ),
        (
            "Maple Mono NF CN Subset",
            "SIL Open Font License 1.1",
            fonts_dir / "MapleMono" / "LICENSE.txt",
            fonts_dir / "MapleMono",
        ),
    ]
    notices = []
    for name, license_name, license_file, asset_dir in candidates:
        if not license_file.exists() or not asset_dir.exists():
            continue
        notices.append(
            BundledAssetNotice(
                name=name,
                license_name=license_name,
                license_file=license_file.relative_to(cwd).as_posix(),
                file_count=sum(
                    path.name.endswith((".ttf", ".ttf.zst")) for path in asset_dir.iterdir()
                ),
            )
        )
    return notices


def adapted_source_notices(cwd: Path) -> list[AdaptedSourceNotice]:
    """Describe source-derived code that cargo metadata cannot attribute."""
    sources = [
        AdaptedSourceNotice(
            component="Alacritty (alacritty_terminal 0.26.0): terminal engine, native PTY and reference fixtures",
            source_revision=ALACRITTY_TERMINAL_REVISION,
            license_name="Apache-2.0",
            license_file="ALACRITTY-LICENSE-APACHE",
        ),
        AdaptedSourceNotice(
            component="alacritty/vte 0.15.0: ANSI interpreter, terminal attributes, scanner and reference events",
            source_revision="3b3da71c34cc1256c7e20981cf03f8eb95e08ffc",
            license_name="Apache-2.0",
            license_file="VTE-LICENSE-APACHE",
        ),
        AdaptedSourceNotice(
            component="doy/vt100-rust 0.16.2: Fernomade remote screen and SSP delta encoder",
            source_revision="eb66ffaf7d771c13303ef73b29f6f2a56fdacecf",
            license_name="MIT",
            license_file="VT100-LICENSE-MIT",
        ),
        AdaptedSourceNotice(
            component="Microsoft Terminal text contrast and gamma correction",
            source_revision=MICROSOFT_TERMINAL_REVISION,
            license_name="MIT",
            # Release packages flatten legal documents into their license directory.
            license_file="MICROSOFT-TERMINAL-LICENSE-MIT",
        )
    ]
    # Theme palettes are independently represented, but retain upstream
    # attribution and pinned provenance alongside other adapted sources.
    for source in sources:
        license_path = cwd / "licenses" / "third-party" / source.license_file
        if not license_path.is_file():
            raise RuntimeError(f"missing adapted-source license: {license_path}")
    return sources


def bundled_asset_table(assets: list[BundledAssetNotice]) -> str:
    lines = ["| Asset | Files | License | License File |", "|---|---:|---|---|"]
    for asset in assets:
        lines.append(
            f"| {table_cell(asset.name)} | {asset.file_count} | "
            f"{table_cell(asset.license_name)} | {table_cell(asset.license_file)} |"
        )
    return "\n".join(lines) + "\n\n"


def adapted_source_table(sources: list[AdaptedSourceNotice]) -> str:
    lines = [
        "| Component | Source Revision | License | License File |",
        "|---|---|---|---|",
    ]
    for source in sources:
        lines.append(
            f"| {table_cell(source.component)} | {table_cell(source.source_revision)} | "
            f"{table_cell(source.license_name)} | {table_cell(source.license_file)} |"
        )
    return "\n".join(lines) + "\n\n"


def build_notices(args: argparse.Namespace) -> tuple[str, int, int]:
    cwd = Path(args.cwd).resolve()
    data = cargo_deny_license_data(cwd)
    bundled_assets = bundled_asset_notices(cwd)
    adapted_sources = adapted_source_notices(cwd)
    exclude_names = set(args.exclude_name) | workspace_package_names(cwd)
    exclude_prefixes = list(args.exclude_prefix)

    crates: list[CrateNotice] = []
    for key, value in data.items():
        name, version, source = parse_cargo_deny_key(key)
        if name in VENDORED_WORKSPACE_PACKAGES:
            # Absolute path sources make generated notices depend on the build checkout.
            source = "vendored in repository"
        else:
            source = normalize_source_url(name, source)
        crate = CrateNotice(
            name=name,
            version=version,
            source=source,
            licenses=tuple(value.get("licenses") or []),
        )
        if not is_excluded(crate, exclude_names, exclude_prefixes):
            crates.append(crate)

    crates.sort(key=lambda crate: (crate.name, crate.version, crate.source))

    license_counts = Counter(license_name for crate in crates for license_name in crate.licenses)
    copyleft_strict = [
        crate for crate in crates if any(is_copyleft(license_name) for license_name in crate.licenses) and not has_permissive_option(crate)
    ]
    copyleft_with_permissive = [
        crate for crate in crates if any(is_copyleft(license_name) for license_name in crate.licenses) and has_permissive_option(crate)
    ]

    generated_at = getattr(
        args,
        "generated_at",
        datetime.now(timezone.utc).isoformat().replace("+00:00", "Z"),
    )
    lines = [
        f"# {args.title}",
        "",
        "This file lists third-party Rust crates and detected licenses, including transitive dependencies.",
        "It is generated from `cargo deny list -f json -l crate`.",
        f"Generated: {generated_at}",
        "",
        "## Summary",
        "",
    ]

    if license_counts:
        for license_name, count in sorted(license_counts.items(), key=lambda item: (-item[1], item[0])):
            lines.append(f"- {license_name}: {count}")
    else:
        lines.append("No third-party crates detected.")
    lines.append("")

    if copyleft_strict or copyleft_with_permissive:
        lines.extend(
            [
                "## Copyleft Notes",
                "",
                "Crates can be multi-licensed. When a crate lists both copyleft and permissive licenses, OxideTerm uses the most permissive compatible option available.",
                "This section is a review prompt for binary distribution; it does not replace legal review.",
                "",
            ]
        )

    output = "\n".join(lines)
    if copyleft_strict:
        output += "### Copyleft (no permissive option detected)\n\n"
        output += crate_table(copyleft_strict)
    if copyleft_with_permissive:
        output += "### Copyleft present, but permissive options also listed\n\n"
        output += crate_table(copyleft_with_permissive)

    output += "## Crates\n\n"
    output += crate_table(crates)
    if adapted_sources:
        output += "## Adapted Source\n\n"
        output += adapted_source_table(adapted_sources)

    if bundled_assets:
        output += "## Bundled Fonts / Assets\n\n"
        output += bundled_asset_table(bundled_assets)
    # Asset attribution must survive notice regeneration during native packaging.
    output += "## Distribution Icon Assets\n\n"
    output += (cwd / "licenses/third-party/DISTRO-ICONS-NOTICE.md").read_text(encoding="utf-8") + "\n"
    output += "## Service Icon Assets\n\n"
    output += (cwd / "licenses/third-party/SERVICE-ICONS-NOTICE.md").read_text(encoding="utf-8") + "\n"
    output += "## Notes\n\n"
    output += "- Multi-license policy: where a crate offers multiple licenses, OxideTerm uses the most permissive compatible option available.\n"
    output += "- License data is generated from crate metadata through cargo-deny and may include multiple licenses per crate.\n"
    output += "- This notice list is for attribution and compliance tracking. It does not replace upstream license texts.\n"
    output += "- The Apache-2.0 license for Zed GPUI and retained GPUI-CE contributions is shipped as `GPUI-LICENSE-APACHE`.\n"

    return output, len(crates), len(copyleft_strict) + len(copyleft_with_permissive)


def main() -> None:
    args = parse_args()
    cwd = Path(args.cwd).resolve()
    output_path = (cwd / args.output).resolve()
    if args.check and output_path.is_file():
        # Preserve the recorded timestamp during verification so dependency
        # changes, rather than the current clock, determine freshness.
        for line in output_path.read_text(encoding="utf-8").splitlines():
            if line.startswith("Generated: "):
                args.generated_at = line.removeprefix("Generated: ")
                break
    output, crate_count, copyleft_count = build_notices(args)
    if args.check:
        if not output_path.is_file() or output_path.read_text(encoding="utf-8") != output:
            raise SystemExit(f"{output_path} is stale; regenerate third-party notices")
        print(f"Verified {output_path.relative_to(Path.cwd())} with {crate_count} crate entries.")
        return
    output_path.write_text(output, encoding="utf-8")
    print(f"Wrote {output_path.relative_to(Path.cwd())} with {crate_count} crate entries ({copyleft_count} copyleft-flagged).")


if __name__ == "__main__":
    main()
