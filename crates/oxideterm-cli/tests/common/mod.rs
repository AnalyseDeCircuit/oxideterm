// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use oxideterm_portable_runtime::PORTABLE_MARKER_FILENAME;

pub struct IsolatedCli {
    pub config: tempfile::TempDir,
    binary: PathBuf,
}

impl IsolatedCli {
    pub fn new() -> Self {
        let binary = Path::new(env!("CARGO_BIN_EXE_oxideterm"));
        let config = tempfile::tempdir_in(binary.parent().unwrap()).unwrap();
        let isolated_binary = config.path().join(binary.file_name().unwrap());
        // Portable mode keeps CLI startup out of the user's system keychain.
        fs::hard_link(binary, &isolated_binary).unwrap();
        fs::write(config.path().join(PORTABLE_MARKER_FILENAME), b"").unwrap();
        Self {
            config,
            binary: isolated_binary,
        }
    }

    pub fn command(&self) -> Command {
        let mut command = Command::new(&self.binary);
        command
            .env_remove("APPIMAGE")
            .env_remove("OXIDETERM_VAULT_PASSWORD")
            .arg("--config-dir")
            .arg(self.config.path());
        command
    }
}
