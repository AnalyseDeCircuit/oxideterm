#!/usr/bin/env python3
"""Zero-compile static audit for GPUI UI conventions across diffs or directories."""

from __future__ import annotations

import argparse
import re
import subprocess
import sys
from dataclasses import dataclass
from pathlib import Path


DEFAULT_SOURCE_ROOT = Path("crates")
VENDORED_CRATE_DIRS = frozenset({"fernomade", "gpui", "vendor"})

OVERSIZED_BACKDROP_RE = re.compile(
    r"\.(?:w|h)\(\s*px\(\s*(\d+(?:_\d+)*(?:\.\d+)?)(?:_f32)?\s*\)\s*\)"
)
OS_NATIVE_DIALOG_RE = re.compile(
    r"\brfd::MessageDialog\b|\bwindow\.prompt\s*\("
)
OVERLAY_POPUP_CALL_RE = re.compile(
    r"\bselect_(?:panel_)?overlay_popup_with_max_height\s*\(|\bselect_(?:panel_)?popup_with_max_height\s*\("
)
DIALOG_CONTENT_CALL_RE = re.compile(r"\bdialog_content\s*\(")
FIXED_DIALOG_WIDTH_RE = re.compile(
    r"\.w\(\s*px\(\s*(\d+(?:_\d+)*(?:\.\d+)?)(?:_f32)?\s*\)\s*\)"
)
MAX_WIDTH_GUARD_RE = re.compile(r"\.max_w_full\s*\(|\.max_w\s*\(")
RAW_BORDER_DIVIDER_RE = re.compile(
    r"\.border_color\(\s*rgb\(\s*[A-Za-z0-9_.]*border\s*\)\s*\)"
)
HAIRLINE_DIVIDER_RE = re.compile(
    r"\bhairline_divider_color\b|\bhost_tools_divider\b"
)
BORDER_EDGE_RE = re.compile(r"\.border_[tb]_1\s*\(")
ROUNDED_METHOD_RE = re.compile(
    r"\.rounded(?:_(?:xs|sm|md|lg|xl|2xl|3xl|full|t|b|l|r|tl|tr|bl|br))?\s*\("
)
OVERFLOW_HIDDEN_RE = re.compile(r"\.overflow_hidden\s*\(")
CLIP_ROUNDED_RE = re.compile(r"\.clip_rounded\s*\(")
GRADIENT_BG_RE = re.compile(r"\.bg\(\s*linear_gradient\s*\(")
PADDING_CALL_RE = re.compile(r"\.p(?:x|y|t|b|l|r)?(?:_\d+|\(\s*px\()")
CHILD_CALL_RE = re.compile(r"\.child\s*\(")
W_FULL_RE = re.compile(r"\.w_full\s*\(")
OCCLUDE_RE = re.compile(r"\.occlude\s*\(")


@dataclass(frozen=True)
class Finding:
    severity: str  # "error" or "warn"
    rule: str
    path: Path
    line: int
    message: str


def is_test_only_path(path: Path) -> bool:
    name = path.name
    if name == "tests.rs" or name.endswith("_tests.rs") or name.endswith("_test.rs"):
        return True
    return "tests" in path.parts


def is_vendored_path(path: Path) -> bool:
    parts = path.parts
    if DEFAULT_SOURCE_ROOT.name in parts:
        idx = parts.index(DEFAULT_SOURCE_ROOT.name)
        if idx + 1 < len(parts) and parts[idx + 1] in VENDORED_CRATE_DIRS:
            return True
    return False


def is_ui_rust_file(path: Path) -> bool:
    if path.suffix != ".rs" or is_vendored_path(path) or is_test_only_path(path):
        return False
    return any("gpui" in part for part in path.parts)


def strip_rust_comments(text: str) -> str:
    """Replace comments with spaces while preserving line numbers and strings."""
    out: list[str] = []
    i = 0
    n = len(text)
    block_depth = 0
    in_string = False
    raw_hashes: int | None = None

    while i < n:
        ch = text[i]
        nxt = text[i + 1] if i + 1 < n else ""

        if block_depth > 0:
            if ch == "/" and nxt == "*":
                block_depth += 1
                out.append("  ")
                i += 2
            elif ch == "*" and nxt == "/":
                block_depth -= 1
                out.append("  ")
                i += 2
            elif ch == "\n":
                out.append("\n")
                i += 1
            else:
                out.append(" ")
                i += 1
            continue

        if raw_hashes is not None:
            out.append(ch)
            if ch == '"' and text[i + 1 : i + 1 + raw_hashes] == "#" * raw_hashes:
                out.append("#" * raw_hashes)
                i += 1 + raw_hashes
                raw_hashes = None
            else:
                i += 1
            continue

        if in_string:
            out.append(ch)
            if ch == "\\" and i + 1 < n:
                out.append(text[i + 1])
                i += 2
            elif ch == '"':
                in_string = False
                i += 1
            else:
                i += 1
            continue

        if ch == "/" and nxt == "/":
            while i < n and text[i] != "\n":
                out.append(" ")
                i += 1
            continue

        if ch == "/" and nxt == "*":
            block_depth = 1
            out.append("  ")
            i += 2
            continue

        if ch == "r" and (nxt == '"' or nxt == "#"):
            j = i + 1
            while j < n and text[j] == "#":
                j += 1
            if j < n and text[j] == '"':
                hashes = j - (i + 1)
                out.append(text[i : j + 1])
                i = j + 1
                raw_hashes = hashes
                continue

        if ch == '"':
            in_string = True
            out.append(ch)
            i += 1
            continue

        out.append(ch)
        i += 1

    return "".join(out)


def find_cfg_test_start_line(lines: list[str]) -> int | None:
    """Return 1-indexed line where a trailing `#[cfg(test)]` module starts."""
    for idx, line in enumerate(lines, start=1):
        stripped = line.strip()
        if stripped.startswith("#[cfg(test)]"):
            # Look ahead briefly for `mod tests` or `mod ...`.
            lookahead = " ".join(
                lines[idx - 1 : min(len(lines), idx + 3)]
            )
            if re.search(r"\bmod\s+[A-Za-z_][A-Za-z0-9_]*", lookahead):
                return idx
    return None


def find_statement_end_offset(text: str, start: int, max_chars: int = 2400) -> int:
    """Scan forward from `start` to the end of the current Rust expression/statement."""
    end_limit = min(len(text), start + max_chars)
    paren = 0
    brace = 0
    bracket = 0
    i = start
    while i < end_limit:
        ch = text[i]
        if ch == "(":
            paren += 1
        elif ch == ")":
            if paren == 0:
                return i
            paren -= 1
        elif ch == "{":
            brace += 1
        elif ch == "}":
            if brace == 0:
                return i
            brace -= 1
        elif ch == "[":
            bracket += 1
        elif ch == "]":
            if bracket == 0:
                return i
            bracket -= 1
        elif ch == ";" and paren == 0 and brace == 0 and bracket == 0:
            return i
        elif ch == "," and paren == 0 and brace == 0 and bracket == 0:
            return i
        i += 1
    return end_limit


def line_number_at(text: str, offset: int) -> int:
    return text.count("\n", 0, offset) + 1


def offset_in_scope(
    line_start: int,
    line_end: int,
    allowed_lines: set[int] | None,
) -> bool:
    if allowed_lines is None:
        return True
    return any(line_start <= ln <= line_end for ln in allowed_lines)


def audit_source(
    path: Path,
    source: str,
    allowed_lines: set[int] | None = None,
) -> list[Finding]:
    """Run static GPUI UI checks on one Rust source file."""
    cleaned = strip_rust_comments(source)
    lines = cleaned.splitlines()
    cfg_test_line = find_cfg_test_start_line(lines)
    if cfg_test_line is not None:
        # Stop scanning once the inline `#[cfg(test)] mod ...` section begins.
        cutoff_lines = lines[: cfg_test_line - 1]
        cleaned = "\n".join(cutoff_lines)
        lines = cutoff_lines

    findings: list[Finding] = []
    seen: set[tuple[str, int]] = set()

    def record(severity: str, rule: str, line: int, message: str) -> None:
        key = (rule, line)
        if key not in seen:
            seen.add(key)
            findings.append(Finding(severity, rule, path, line, message))

    # 1. Oversized fake backdrop (e.g. `.w(px(10_000.0))`)
    for match in OVERSIZED_BACKDROP_RE.finditer(cleaned):
        dim = float(match.group(1).replace("_", ""))
        if dim < 5000.0:
            continue
        ln = line_number_at(cleaned, match.start())
        if offset_in_scope(ln, ln, allowed_lines):
            record(
                "error",
                "oversized-fake-backdrop",
                ln,
                "Avoid oversized fake backdrop dimensions; use `.on_mouse_down_out(...)` or `oxideterm_gpui_ui::modal::popover_backdrop()`.",
            )

    # 2. Forbidden OS-native dialogs
    for match in OS_NATIVE_DIALOG_RE.finditer(cleaned):
        ln = line_number_at(cleaned, match.start())
        if offset_in_scope(ln, ln, allowed_lines):
            record(
                "error",
                "os-native-dialog-call",
                ln,
                "Do not invoke OS-native dialogs/prompts; use project GPUI dialog components in `oxideterm-gpui-ui`.",
            )

    # 3 & 4. Overlay popup checks (`w_full` inside anchored popup, missing `.occlude()`)
    is_select_primitive_file = path.as_posix().endswith("oxideterm-gpui-ui/src/select.rs")
    if not is_select_primitive_file:
        for match in OVERLAY_POPUP_CALL_RE.finditer(cleaned):
            stmt_end = find_statement_end_offset(cleaned, match.start())
            snippet = cleaned[match.start() : stmt_end]
            start_ln = line_number_at(cleaned, match.start())
            end_ln = line_number_at(cleaned, stmt_end)
            if not offset_in_scope(start_ln, end_ln, allowed_lines):
                continue
            w_full_match = W_FULL_RE.search(snippet)
            if w_full_match:
                err_ln = line_number_at(cleaned, match.start() + w_full_match.start())
                record(
                    "error",
                    "anchored-popup-w-full",
                    err_ln,
                    "Do not call `.w_full()` on an overlay popup hosted in `anchored()`; pass an explicit clamped width to `select_overlay_popup_with_max_height`.",
                )
            if not OCCLUDE_RE.search(snippet):
                record(
                    "warn",
                    "popup-missing-occlude",
                    start_ln,
                    "Overlay popup should call `.occlude()` so pointer and hover events do not bleed through.",
                )

    # 5. Dialog fixed width without `.max_w_full()` / `.max_w(...)`
    for match in DIALOG_CONTENT_CALL_RE.finditer(cleaned):
        stmt_end = find_statement_end_offset(cleaned, match.start(), max_chars=900)
        snippet = cleaned[match.start() : stmt_end]
        # Only inspect the header of the builder chain before the first `.child(`
        first_child = snippet.find(".child(")
        header_chain = snippet[:first_child] if first_child != -1 else snippet
        width_match = FIXED_DIALOG_WIDTH_RE.search(header_chain)
        if not width_match:
            continue
        width_val = float(width_match.group(1).replace("_", ""))
        if width_val < 360.0:
            continue
        start_ln = line_number_at(cleaned, match.start())
        end_ln = line_number_at(cleaned, match.start() + len(header_chain))
        if not offset_in_scope(start_ln, end_ln, allowed_lines):
            continue
        if not MAX_WIDTH_GUARD_RE.search(header_chain):
            w_ln = line_number_at(cleaned, match.start() + width_match.start())
            record(
                "warn",
                "dialog-fixed-width-without-max-w-full",
                w_ln,
                "Pair fixed dialog `.w(px(...))` with `.max_w_full()` so narrow windows do not clip the modal.",
            )

    # 6. Raw `rgb(theme.border)` dividers inside dialog files without Modern hairline adaptation
    if DIALOG_CONTENT_CALL_RE.search(cleaned):
        for match in BORDER_EDGE_RE.finditer(cleaned):
            stmt_end = find_statement_end_offset(cleaned, match.start(), max_chars=400)
            snippet = cleaned[match.start() : stmt_end]
            first_child = snippet.find(".child(")
            chain = snippet[:first_child] if first_child != -1 else snippet
            raw_match = RAW_BORDER_DIVIDER_RE.search(chain)
            if not raw_match or HAIRLINE_DIVIDER_RE.search(chain):
                continue
            err_ln = line_number_at(cleaned, match.start() + raw_match.start())
            if offset_in_scope(err_ln, err_ln, allowed_lines):
                record(
                    "warn",
                    "dialog-raw-border-divider",
                    err_ln,
                    "Dialog header/footer divider uses raw `rgb(...border)`; adapt Modern shell with `hairline_divider_color(tokens, false)`.",
                )

    # 7. Rounded container with `.overflow_hidden()` missing `.clip_rounded()`
    for match in OVERFLOW_HIDDEN_RE.finditer(cleaned):
        # Scan backward within the same builder chain (up to 400 chars or previous `;` / `{`)
        win_start = max(0, match.start() - 400)
        prefix = cleaned[win_start : match.start()]
        for sep in (";", "{", "}"):
            pos = prefix.rfind(sep)
            if pos != -1:
                prefix = prefix[pos + 1 :]
        stmt_end = find_statement_end_offset(cleaned, match.start(), max_chars=300)
        suffix = cleaned[match.start() : stmt_end]
        first_child = suffix.find(".child(")
        if first_child != -1:
            suffix = suffix[:first_child]
        chain = prefix + suffix
        if not ROUNDED_METHOD_RE.search(chain):
            continue
        if CLIP_ROUNDED_RE.search(chain):
            continue
        ln = line_number_at(cleaned, match.start())
        if offset_in_scope(ln, ln, allowed_lines):
            record(
                "warn",
                "rounded-overflow-hidden-without-clip",
                ln,
                "Rounded container with `.overflow_hidden()` should pair `.clip_rounded()` to avoid rectangular corner bleed in GPUI.",
            )

    # 8. Gradient-filled padded wrapper around child (tab_surface fill-leak anti-pattern)
    for match in GRADIENT_BG_RE.finditer(cleaned):
        win_start = max(0, match.start() - 350)
        prefix = cleaned[win_start : match.start()]
        for sep in (";", "{"):
            pos = prefix.rfind(sep)
            if pos != -1:
                prefix = prefix[pos + 1 :]
        stmt_end = find_statement_end_offset(cleaned, match.start(), max_chars=350)
        chain = prefix + cleaned[match.start() : stmt_end]
        if PADDING_CALL_RE.search(chain) and CHILD_CALL_RE.search(chain):
            ln = line_number_at(cleaned, match.start())
            if offset_in_scope(ln, ln, allowed_lines):
                record(
                    "warn",
                    "gradient-wrapper-over-child",
                    ln,
                    "Padded `linear_gradient` wrapper around a child can flood the interior under `tab_surface` wallpaper/glass; prefer a hollow `PathBuilder::stroke` overlay.",
                )

    return findings


def git_changed_lines_by_file(base: str | None) -> tuple[dict[Path, set[int]], set[Path]]:
    """Return changed/added line numbers per tracked file and the set of untracked files."""
    diff_args = ["git", "diff", "--unified=0", "--no-color"]
    if base:
        diff_args.append(base)
    else:
        diff_args.append("HEAD")
    proc = subprocess.run(diff_args, capture_output=True, text=True, check=False)
    changed: dict[Path, set[int]] = {}
    current_path: Path | None = None
    hunk_re = re.compile(r"^@@ -\d+(?:,\d+)? \+(\d+)(?:,(\d+))? @@")

    for line in proc.stdout.splitlines():
        if line.startswith("+++ b/"):
            current_path = Path(line[6:])
        elif line.startswith("@@ ") and current_path is not None:
            m = hunk_re.match(line)
            if not m:
                continue
            start = int(m.group(1))
            count = int(m.group(2)) if m.group(2) is not None else 1
            if count > 0:
                changed.setdefault(current_path, set()).update(
                    range(start, start + count)
                )

    untracked_proc = subprocess.run(
        ["git", "ls-files", "--others", "--exclude-standard"],
        capture_output=True,
        text=True,
        check=False,
    )
    untracked = {
        Path(line.strip())
        for line in untracked_proc.stdout.splitlines()
        if line.strip()
    }
    return changed, untracked


def collect_targets(
    paths: list[Path],
    scan_all: bool,
    base: str | None,
) -> list[tuple[Path, set[int] | None]]:
    if scan_all or paths:
        roots = paths if paths else [DEFAULT_SOURCE_ROOT]
        targets: list[tuple[Path, set[int] | None]] = []
        for root in roots:
            if root.is_file():
                targets.append((root, None))
            elif root.is_dir():
                for file_path in sorted(root.rglob("*.rs")):
                    if is_ui_rust_file(file_path):
                        targets.append((file_path, None))
        return targets

    changed_lines, untracked = git_changed_lines_by_file(base)
    targets = []
    for file_path in sorted(set(changed_lines.keys()) | untracked):
        if not file_path.exists() or not is_ui_rust_file(file_path):
            continue
        if file_path in untracked:
            targets.append((file_path, None))
        else:
            lines = changed_lines.get(file_path)
            if lines:
                targets.append((file_path, lines))
    return targets


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description="Static GPUI UI audit for common overlay, dialog, wallpaper, and layout regressions."
    )
    parser.add_argument(
        "--path",
        type=Path,
        action="append",
        default=[],
        help="File or directory to audit directly instead of git diff.",
    )
    parser.add_argument(
        "--all",
        action="store_true",
        help="Audit all GPUI UI Rust files under crates/ instead of only git diff.",
    )
    parser.add_argument(
        "--base",
        type=str,
        default=None,
        help="Git revision to diff against (default: HEAD).",
    )
    parser.add_argument(
        "--strict",
        action="store_true",
        help="Treat warnings as errors.",
    )
    parser.add_argument(
        "--show-warnings",
        action="store_true",
        help="Print warning details (otherwise only the count is shown).",
    )
    parser.add_argument(
        "--show-all",
        action="store_true",
        help="Print all errors and warnings without truncation.",
    )
    return parser.parse_args()


def format_finding(finding: Finding) -> str:
    return (
        f"[{finding.severity.upper()}] {finding.path}:{finding.line} "
        f"[{finding.rule}] {finding.message}"
    )


def format_limited_section(
    title: str,
    items: list[str],
    limit: int | None,
    *,
    show_items: bool,
) -> list[str]:
    if not show_items:
        return [f"{title}: {len(items)}"]
    lines = [f"{title}: {len(items)}"]
    visible = items if limit is None else items[:limit]
    lines.extend(f"  - {item}" for item in visible)
    if limit is not None and len(items) > limit:
        lines.append(f"  ... {len(items) - limit} more")
    return lines


def main() -> int:
    args = parse_args()
    targets = collect_targets(args.path, args.all, args.base)

    findings: list[Finding] = []
    for file_path, allowed_lines in targets:
        source = file_path.read_text(encoding="utf-8", errors="replace")
        findings.extend(audit_source(file_path, source, allowed_lines))

    limit = None if args.show_all else 30
    errors = [format_finding(f) for f in findings if f.severity == "error"]
    warnings = [format_finding(f) for f in findings if f.severity == "warn"]

    out = [f"Audited UI files: {len(targets)}"]
    out.extend(format_limited_section("Errors", errors, limit, show_items=True))
    out.extend(
        format_limited_section(
            "Warnings",
            warnings,
            limit,
            show_items=args.show_warnings or args.show_all or args.strict,
        )
    )
    print("\n".join(out))
    return 1 if (errors or (args.strict and warnings)) else 0


if __name__ == "__main__":
    raise SystemExit(main())
