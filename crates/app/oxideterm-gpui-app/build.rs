use std::env;

#[path = "../../../scripts/build/windows_resources.rs"]
mod windows_resources;

fn main() {
    println!("cargo:rerun-if-changed=resources/windows/app.rc");
    println!("cargo:rerun-if-changed=resources/icons/icon.ico");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    windows_resources::compile(
        "oxideterm-native",
        "OxideTerm",
        env!("CARGO_PKG_VERSION"),
        Some("resources/windows/app.rc"),
    );
}
