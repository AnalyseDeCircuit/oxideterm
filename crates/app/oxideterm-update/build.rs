// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

#[path = "../../../scripts/build/windows_resources.rs"]
mod windows_resources;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    // The library has a fixed crate version, but its helper ships with the host release.
    let manifest = "../../../Cargo.toml";
    println!("cargo:rerun-if-changed={manifest}");
    let workspace = std::fs::read_to_string(manifest)
        .expect("failed to read workspace manifest")
        .parse::<toml::Table>()
        .expect("invalid workspace manifest");
    let version = workspace["workspace"]["package"]["version"]
        .as_str()
        .expect("missing workspace.package.version");
    windows_resources::compile(
        "oxideterm-update-helper",
        "OxideTerm Update Helper",
        version,
        None,
    );
}
