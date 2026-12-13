// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

use oxideterm_portable_runtime::PORTABLE_MARKER_FILENAME;
use serde_json::{Value, json};

fn isolated_cli() -> impl Fn(&[&str]) -> Output {
    let binary = Path::new(env!("CARGO_BIN_EXE_oxideterm"));
    let config = tempfile::tempdir_in(binary.parent().unwrap()).unwrap();
    let isolated_binary = config.path().join(binary.file_name().unwrap());
    // Use portable mode so CLI startup does not provision a system keychain entry.
    fs::hard_link(binary, &isolated_binary).unwrap();
    fs::write(config.path().join(PORTABLE_MARKER_FILENAME), b"").unwrap();
    move |args: &[&str]| {
        Command::new(&isolated_binary)
            .env_remove("APPIMAGE")
            .env_remove("OXIDETERM_VAULT_PASSWORD")
            .arg("--config-dir")
            .arg(config.path())
            .arg("quick-commands")
            .args(args)
            .arg("--json")
            .output()
            .unwrap()
    }
}

fn successful(invoke: impl Fn(&[&str]) -> Output) -> impl Fn(&[&str]) -> Value {
    move |args| {
        let output = invoke(args);
        assert!(output.status.success(), "{args:?}: {output:?}");
        let envelope: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(envelope["ok"], true);
        envelope["data"].clone()
    }
}

#[test]
fn quick_command_exact_id_takes_precedence_over_an_earlier_name() {
    let run = successful(isolated_cli());
    let created = run(&["create", "--name", "DemoDate", "--command", "date", "--yes"]);
    let id = created["changes"][0]["target"].as_str().unwrap();
    run(&["edit", "qc-pwd", "--name", id, "--yes"]);

    assert_eq!(run(&["show", id])["command"]["id"], id);
    let edit = run(&["edit", id, "--name", "Renamed", "--dry-run"]);
    assert_eq!(edit["changes"][0]["target"], id);
    let delete = run(&["delete", id, "--dry-run"]);
    assert_eq!(delete["changes"][0]["target"], id);
    assert_eq!(
        run(&["show", &id.to_ascii_uppercase()])["command"]["id"],
        "qc-pwd"
    );
}

#[test]
fn quick_command_description_edit_previews_persists_and_skips_unchanged() {
    let invoke = isolated_cli();
    let run = successful(&invoke);

    run(&[
        "create",
        "--name",
        "DemoUptime",
        "--command",
        "uptime",
        "--description",
        "old",
        "--protocol",
        "ssh",
        "--yes",
    ]);
    let preview = run(&["edit", "DemoUptime", "--description", "new", "--dry-run"]);
    assert_eq!(preview["dryRun"], true);
    assert_eq!(preview["applied"], false);
    assert_eq!(preview["changes"].as_array().unwrap().len(), 1);
    assert_eq!(preview["changes"][0]["action"], "edit");
    assert_eq!(
        run(&["show", "DemoUptime"])["command"]["description"],
        "old"
    );

    let applied = run(&["edit", "DemoUptime", "--description", "new", "--yes"]);
    assert_eq!(applied["applied"], true);
    assert_eq!(applied["changes"], preview["changes"]);
    let saved = run(&["show", "DemoUptime"]);
    assert_eq!(saved["command"]["description"], "new");

    let equivalent_edits: &[&[&str]] = &[
        &["edit", "DemoUptime", "--description", "new", "--yes"],
        &["edit", "DemoUptime", "--description", " new ", "--yes"],
        &[
            "edit",
            "DemoUptime",
            "--protocol",
            "ssh",
            "--protocol",
            "ssh",
            "--yes",
        ],
    ];
    for args in equivalent_edits {
        let unchanged = run(args);
        assert_eq!(unchanged["applied"], false);
        assert_eq!(unchanged["changes"], json!([]));
        assert_eq!(run(&["show", "DemoUptime"])["command"], saved["command"]);
    }

    let too_long = "x".repeat(1025);
    for mode in ["--dry-run", "--yes"] {
        let output = invoke(&["edit", "DemoUptime", "--description", &too_long, mode]);
        assert!(!output.status.success());
        let result: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(result["error"]["code"], "quick_commands_write_failed");
    }
}
