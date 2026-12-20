// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

#[path = "../../../scripts/build/windows_resources.rs"]
mod windows_resources;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        windows_resources::compile(
            "oxideterm",
            "OxideTerm CLI",
            env!("CARGO_PKG_VERSION"),
            None,
        );
    }
}
