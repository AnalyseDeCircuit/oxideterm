# Repository Scripts

Scripts are grouped by responsibility:

- `automation/`: maintenance routing, safety policy, and shadow-analysis tools;
- `build/`: local artifact builders for the CLI and remote agent;
- `ci/`: shared CI environment setup;
- `quality/`: repository and vendored-source audits;
- `release/`: versioning, legal notices, packaging, and package verification;
- `tests/`: unit tests for repository automation.

Run scripts from the repository root unless a script documents otherwise.

## Screenshot capture & framing

Launch OxideTerm against an isolated temporary `HOME` seeded from `scripts/screenshots/demo-fixture.json` (never touching your real `~/.oxideterm`), capture its native macOS window at a fixed logical size (`1710x993`), and automatically frame it onto the `3820x2232` README studio backdrop (requires macOS Screen Recording permission, `Pillow`, and `numpy`):

```bash
# Single-shot Welcome capture (dark UI + automatic light backdrop)
python3 scripts/capture_screenshots.py -o /tmp/welcome.png

# Interactive studio session: click any view/dialog, press Enter to snap & frame
python3 scripts/capture_screenshots.py --interactive --out-dir /tmp/shots

# Light UI + Simplified Chinese + automatic dark backdrop
python3 scripts/capture_screenshots.py --scheme light --language zh-CN -o /tmp/welcome-zh.png
```

To frame existing raw macOS window screenshots standalone:

```bash
python3 scripts/frame_screenshots.py raw.png -o docs/screenshots/dashboard.png
python3 scripts/frame_screenshots.py a.png b.png --out-dir docs/screenshots --backdrop light
python3 scripts/frame_screenshots.py light-ui.png -o docs/screenshots/out.png --backdrop dark
```

## Project statistics

Use Python 3.11+ and Git; no Python packages or Cargo build are needed:

```bash
python3 scripts/project-stats.py
python3 scripts/project-stats.py --by-crate --by-dir
python3 scripts/project-stats.py --include-vendor
```

The same options are available through `just stats`, for example
`just stats --by-crate --by-dir` or `just stats --include-vendor`.

The script counts tracked files and non-ignored local files. Project source is
reported separately from documentation/configuration. `--include-vendor` adds a
separate table for Zed GPUI, the vendored crates and Fernomade's adapted screen, including their local
patches; it does not add those lines to the project-source total. External Cargo
dependencies, including the standalone russh repository, are outside the scan.
Nested Cargo packages such as `fernomade/*` and the standalone `agent` are resolved
from their own manifests.

Build outputs, asset/resource directories, and the generated theme/icon Rust
tables are excluded. `.github` workflows and Python scripts are included.
Code/comment counts are line-based estimates, not language-parser results;
multiline strings can resemble comments. Test code remains in source totals;
the old brace-based inline-test estimate is no longer reported as a test ratio.
