python := if os() == "windows" { "py -3" } else { "python3" }

# List the available repository tasks.
default:
    @just --list

# Check Rust formatting without rewriting files.
fmt:
    cargo fmt --all -- --check

# Run OxideTerm with optional Cargo arguments.
run *args:
    cargo run {{ args }}

# Prune stale Cargo build-dir-v2 and incremental hash caches while keeping active artifacts.
sweep *args:
    {{ python }} scripts/build/sweep_target.py {{ args }}

# Generate the aggregated third-party license notices.
notices:
    {{ python }} scripts/release/generate_third_party_notices.py

# Report project code statistics with optional grouping and vendor flags.
stats *args:
    {{ python }} scripts/project-stats.py {{ args }}

# Audit Rust test quality across the current diff or optional script flags.
audit-tests *args:
    {{ python }} scripts/quality/audit_tests.py {{ args }}

# Build and stage the CLI companion for an optional target triple.
build-cli target="":
    bash scripts/build/build-cli.sh {{ target }}

# Build and stage the bundled Linux remote agents.
build-agent:
    bash scripts/build/build-agent.sh

# Run the terminal throughput benchmark in the active OxideTerm terminal.
benchmark:
    sh benchmark/benchmark.sh

# Update the workspace version, with optional bump script flags.
bump-version version *options:
    {{ python }} scripts/release/bump_version.py {{ options }} {{ version }}

# Build native release packages for an optional target triple.
package target="":
    {{ python }} scripts/release/package_native.py {{ target }}
