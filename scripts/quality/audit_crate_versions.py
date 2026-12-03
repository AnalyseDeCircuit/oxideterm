#!/usr/bin/env python3
"""Audit OxideTerm workspace crate version decoupling.

Internal `oxideterm-*` library crates stay on a fixed crate version (`0.1.0`)
so release version bumps do not invalidate Cargo's compile cache across ~90
crates. Only release entrypoint crates inherit `version.workspace = true`, and
internal crates must read the host release version via
`oxideterm_environment::app_version()` instead of `CARGO_PKG_VERSION`.
"""

from __future__ import annotations

import re
import sys
import tomllib
from pathlib import Path


ROOT_DIR = Path(__file__).resolve().parents[2]
WORKSPACE_MANIFEST = ROOT_DIR / "Cargo.toml"

# Release entrypoint crates that compile the workspace release version and
# register it via `oxideterm_environment::init_app_version`.
WORKSPACE_VERSION_CRATES = frozenset(
    {
        "oxideterm-cli",
        "oxideterm-gpui-app",
        "oxideterm-gpui-web",
    }
)

CARGO_PKG_VERSION_RE = re.compile(
    r"""(?:\b(?:option_)?env!\s*\(|\benv::var(?:_os)?\s*\()\s*"CARGO_PKG_VERSION(?:_[A-Z]+)?"\s*\)"""
)
BLOCK_COMMENT_RE = re.compile(r"/\*.*?\*/", re.DOTALL)


def load_toml(path: Path) -> dict:
    with path.open("rb") as source:
        return tomllib.load(source)


def strip_rust_comments(source: str) -> str:
    """Strip Rust block and line comments while preserving line count."""
    without_blocks = BLOCK_COMMENT_RE.sub(
        lambda match: "\n" * match.group(0).count("\n"),
        source,
    )
    cleaned_lines = []
    for line in without_blocks.splitlines():
        # Strip `//` line comments outside string literals (sufficient for
        # avoiding false positives in doc comments and commented-out code).
        in_string = False
        escaped = False
        cut = len(line)
        for index, char in enumerate(line):
            if escaped:
                escaped = False
                continue
            if char == "\\" and in_string:
                escaped = True
                continue
            if char == '"':
                in_string = not in_string
                continue
            if not in_string and char == "/" and index + 1 < len(line) and line[index + 1] == "/":
                cut = index
                break
        cleaned_lines.append(line[:cut])
    return "\n".join(cleaned_lines)


def iter_crate_rust_files(crate_dir: Path):
    for path in sorted(crate_dir.rglob("*.rs")):
        if "target" in path.relative_to(crate_dir).parts:
            continue
        yield path


def audit_workspace(root_dir: Path = ROOT_DIR) -> tuple[list[str], int]:
    manifest = load_toml(root_dir / "Cargo.toml")
    members = manifest.get("workspace", {}).get("members", [])

    errors: list[str] = []
    seen_workspace_version_crates: set[str] = set()
    decoupled_internal_crates = 0

    for member in members:
        crate_dir = root_dir / member
        crate_manifest_path = crate_dir / "Cargo.toml"
        crate_manifest = load_toml(crate_manifest_path)
        package = crate_manifest.get("package", {})
        name = package.get("name")
        version = package.get("version")
        uses_workspace_version = isinstance(version, dict) and version.get("workspace") is True
        rel_manifest = crate_manifest_path.relative_to(root_dir)

        if uses_workspace_version:
            seen_workspace_version_crates.add(name)
            if name not in WORKSPACE_VERSION_CRATES:
                errors.append(
                    f"{rel_manifest}: internal crate '{name}' uses version.workspace = true; "
                    f"keep a fixed version (e.g. \"0.1.0\") so release bumps do not rebuild it"
                )
            continue

        if name in WORKSPACE_VERSION_CRATES:
            errors.append(
                f"{rel_manifest}: release entrypoint crate '{name}' must use version.workspace = true"
            )
            continue

        if not isinstance(name, str) or not name.startswith("oxideterm-"):
            continue

        decoupled_internal_crates += 1
        for rs_file in iter_crate_rust_files(crate_dir):
            cleaned = strip_rust_comments(rs_file.read_text(encoding="utf-8"))
            for line_number, line in enumerate(cleaned.splitlines(), start=1):
                if CARGO_PKG_VERSION_RE.search(line):
                    rel_path = rs_file.relative_to(root_dir)
                    errors.append(
                        f"{rel_path}:{line_number}: decoupled internal crate '{name}' reads "
                        f"CARGO_PKG_VERSION; use oxideterm_environment::app_version() instead"
                    )

    missing_entrypoints = sorted(WORKSPACE_VERSION_CRATES - seen_workspace_version_crates)
    for name in missing_entrypoints:
        if not any(f"'{name}'" in err for err in errors):
            errors.append(
                f"Cargo.toml: expected release entrypoint crate '{name}' in workspace members"
            )

    return errors, decoupled_internal_crates


def main() -> int:
    errors, decoupled_count = audit_workspace()
    if errors:
        for error in errors:
            print(f"ERROR: {error}", file=sys.stderr)
        print(f"\nFound {len(errors)} crate version decoupling violation(s).", file=sys.stderr)
        return 1

    print(
        f"OK: {len(WORKSPACE_VERSION_CRATES)} entrypoint crates use version.workspace = true; "
        f"{decoupled_count} internal oxideterm-* crates are decoupled with no CARGO_PKG_VERSION reads."
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
