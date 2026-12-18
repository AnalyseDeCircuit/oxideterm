// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{env, fs, path::PathBuf};

/// Keep the fixed Windows version in sync with NSIS while retaining the full
/// release label (including prerelease identifiers) in Explorer's text fields.
fn version_resource(binary: &str, description: &str, version: &str) -> String {
    let release = version.split('+').next().unwrap();
    let (core, flags) = match release.split_once('-') {
        Some((core, _)) => (core, 0x2), // VS_FF_PRERELEASE
        None => (release, 0),
    };
    let [major, minor, patch]: [u16; 3] = core
        .split('.')
        .map(|part| {
            part.parse::<u16>()
                .expect("Windows version components must fit in u16")
        })
        .collect::<Vec<_>>()
        .try_into()
        .expect("expected a three-part release version");

    format!(
        r#"LANGUAGE 9, 1
1 VERSIONINFO
 FILEVERSION {major},{minor},{patch},0
 PRODUCTVERSION {major},{minor},{patch},0
 FILEFLAGSMASK 0x3fL
 FILEFLAGS {flags}
 FILEOS 0x40004L
 FILETYPE 1
 FILESUBTYPE 0
BEGIN
    BLOCK "StringFileInfo"
    BEGIN
        BLOCK "040904B0"
        BEGIN
            VALUE "CompanyName", "AnalyseDeCircuit\0"
            VALUE "FileDescription", "{description}\0"
            VALUE "FileVersion", "{version}\0"
            VALUE "InternalName", "{binary}\0"
            VALUE "LegalCopyright", "Copyright (C) 2026 AnalyseDeCircuit\0"
            VALUE "OriginalFilename", "{binary}.exe\0"
            VALUE "ProductName", "OxideTerm\0"
            VALUE "ProductVersion", "{version}\0"
        END
    END
    BLOCK "VarFileInfo"
    BEGIN
        VALUE "Translation", 0x0409, 1200
    END
END
"#
    )
}

pub fn compile(binary: &str, description: &str, version: &str, app_rc: Option<&str>) {
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo must set OUT_DIR"));
    let resource = out.join("oxideterm-version.rc");
    fs::write(&resource, version_resource(binary, description, version))
        .expect("failed to write Windows version resource");
    // The GUI includes this file from its icon resource. Scope the linker
    // argument to the executable so the updater library never exports it.
    let source = app_rc.map(PathBuf::from).unwrap_or(resource);
    embed_resource::compile_for(source, [binary], embed_resource::NONE)
        .manifest_optional()
        .expect("failed to embed Windows executable resources");
}
