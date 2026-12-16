// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

mod common;

use common::IsolatedCli;
use oxideterm_connections::{ConnectionStore, SavedAuth, SavedConnection};
use serde_json::{Value, json};
use std::{fs, path::PathBuf};

impl IsolatedCli {
    fn path(&self) -> PathBuf {
        self.config.path().join("connections.json")
    }

    fn write(&self, args: &[&str]) -> Value {
        let output = self
            .command()
            .arg("connections")
            .args(args)
            .args(["--no-backup", "--json"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{args:?}: {output:?}");
        let response: Value = serde_json::from_slice(&output.stdout).unwrap();
        response["data"].clone()
    }

    fn create_target(&self) {
        self.write(&[
            "create",
            "--name",
            "Target",
            "--host",
            "server.test",
            "--user",
            "user",
            "--yes",
        ]);
    }

    fn edit_spec(&self, patch: Value) -> Value {
        let spec = self.config.path().join("patch.json");
        fs::write(&spec, patch.to_string()).unwrap();
        self.write(&["edit", "Target", "--spec", spec.to_str().unwrap(), "--yes"])
    }

    fn rejected(&self, args: &[&str]) -> String {
        let output = self
            .command()
            .arg("connections")
            .args(args)
            .args(["--no-backup", "--json"])
            .output()
            .unwrap();
        assert!(!output.status.success(), "{args:?}");
        let response: Value = serde_json::from_slice(&output.stdout).unwrap();
        response["error"]["code"].as_str().unwrap().to_owned()
    }

    fn saved(&self) -> SavedConnection {
        ConnectionStore::load_read_only(self.path())
            .unwrap()
            .connections()[0]
            .clone()
    }

    fn show(&self) -> String {
        let output = self
            .command()
            .args(["connections", "show", "Target"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    }
}

#[test]
fn connections_preview_password_rotation_without_printing_or_saving_the_password() {
    let cli = IsolatedCli::new();
    cli.create_target();
    cli.write(&["edit", "Target", "--auth", "password", "--yes"]);
    let before = fs::read(cli.path()).unwrap();
    let marker = "synthetic-password-for-redaction";
    let output = cli
        .command()
        .env("TEST_SSH_PASSWORD", marker)
        .args([
            "connections",
            "edit",
            "Target",
            "--auth",
            "password",
            "--password-env",
            "TEST_SSH_PASSWORD",
            "--dry-run",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(output.status.success());
    for stream in [&output.stdout, &output.stderr] {
        assert!(!String::from_utf8_lossy(stream).contains(marker));
    }
    let response: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(response["data"]["changes"][0]["action"], "editAuthSecret");
    assert_eq!(fs::read(cli.path()).unwrap(), before);
}

#[test]
fn connections_reject_invalid_shared_logins_in_preview_and_on_write() {
    let cli = IsolatedCli::new();
    let data = json!({"ssh_login_credentials": [{
        "id": "invalid", "name": "Broken", "revision": "r1", "auth": {"type": "key", "key_path": ""}
    }]})
    .to_string();
    fs::write(cli.path(), &data).unwrap();
    for mode in ["--dry-run", "--yes"] {
        assert_eq!(
            cli.rejected(&[
                "create",
                "--name",
                "Target",
                "--host",
                "server.test",
                "--user",
                "user",
                "--auth",
                "login-credential",
                "--login-credential",
                "Broken",
                mode,
            ]),
            "runtime_error"
        );
        assert_eq!(fs::read_to_string(cli.path()).unwrap(), data);
    }
}

#[test]
fn connections_edit_only_the_selected_proxy_endpoint_and_preserve_its_options() {
    let cli = IsolatedCli::new();
    let data = json!({
        "ssh_login_credentials": [
            {"id": "team", "name": "Team SSH", "revision": "r1", "auth": {"type": "agent"}},
            {"id": "ops", "name": "Ops SSH", "revision": "r2", "auth": {"type": "agent"}}
        ],
        "totp_credentials": [{
            "id": "mfa", "name": "OTP", "parameters": {"algorithm":"Sha1","digits":6,"period":30},
            "enabled": true, "prompt_pattern": "otp", "secret_revision": "test", "updated_at":"2026-10-15T00:00:00Z"
        }]
    });
    fs::write(cli.path(), data.to_string()).unwrap();
    cli.create_target();
    let login = |credential: &str| json!({"type":"login_credential", "credential":credential});
    let added = cli.edit_spec(json!({
        "auth":login("team"),
        "proxyChain":[{"host":"jump.test","port":2222,"username":"jump","auth": login("ops"),
            "totpCredential":"OTP","agentForwarding":true,"legacySshCompatibility":true}]
    }));
    let before = cli.saved();
    let target = format!("{}.proxyChain[0]", before.id);
    let additions = added["changes"].as_array().unwrap();
    let spec = cli.config.path().join("remove.json");
    fs::write(&spec, r#"{"proxyChain":[]}"#).unwrap();
    let removal = cli.write(&[
        "edit",
        "Target",
        "--spec",
        spec.to_str().unwrap(),
        "--dry-run",
    ]);
    let removals = removal["changes"].as_array().unwrap();
    for (action, value) in [
        ("editProxyEndpoint", "jump@jump.test:2222"),
        ("editAuth", "shared"),
        ("editLoginCredential", "ops"),
        ("editTotpCredential", "mfa"),
    ] {
        assert!(
            additions.contains(&json!({
                "action": action, "target":target, "before": null, "after":value
            })),
            "{action}"
        );
        assert!(
            removals.contains(&json!({
                "action": action, "target":target, "before": value, "after":null
            })),
            "{action}"
        );
    }
    assert_eq!(before.auth.shared_credential_id(), Some("team"));
    assert_eq!(
        before.proxy_chain[0].auth.shared_credential_id(),
        Some("ops")
    );
    let changes = cli.edit_spec(json!({"proxyChain":[
        {"host":"jump.test","username":"jump","auth":login("team ssh")}
    ]}));
    assert_eq!(
        changes["changes"],
        json!([{
            "action":"editLoginCredential","target": format!("{}.proxyChain[0]", before.id),
            "before":"ops","after":"team"
        }])
    );
    let hop = &cli.saved().proxy_chain[0];
    assert_eq!(hop.auth.shared_credential_id(), Some("team"));
    assert_eq!(hop.port, 2222);
    assert_eq!(hop.totp_credential_id.as_deref(), Some("mfa"));
    assert!(hop.agent_forwarding && hop.legacy_ssh_compatibility);

    cli.edit_spec(json!({"proxyChain":[{"host":"jump.test","username":"jump",
        "clearTotpCredential":true,"agentForwarding":false}]}));
    let cleared = &cli.saved().proxy_chain[0];
    assert_eq!(cleared.totp_credential_id, None);
    assert!(!cleared.agent_forwarding && cleared.legacy_ssh_compatibility);
    assert_eq!(cleared.auth.shared_credential_id(), Some("team"));
    cli.edit_spec(json!({"proxyChain":[{"host":"jump.test","username":"jump","auth":{"type":"empty_password"}}]}));
    assert!(cli.saved().proxy_chain[0].auth.uses_empty_password());
    cli.edit_spec(json!({"proxyChain":[{
        "host":"jump.test","username":"jump","port":22,"auth":{"type":"empty_password"}
    }]}));
    let replaced = &cli.saved().proxy_chain[0];
    assert_eq!(replaced.port, 22);
    assert!(!replaced.legacy_ssh_compatibility);
    cli.edit_spec(json!({"proxyChain":[{"host":"other.test","username":"jump","auth":{"type":"empty_password"}}]}));
    assert_eq!(cli.saved().proxy_chain[0].host, "other.test");
    cli.edit_spec(json!({"proxyChain":[{
        "host":"other.test","username":"jump",
        "auth":{"type":"kerberos_preferred","fallback":login("ops")}
    }]}));
    assert_eq!(
        cli.saved().proxy_chain[0].auth.gssapi_options(),
        Some((None, false))
    );
    cli.edit_spec(json!({"proxyChain":[{
        "host":"other.test","username":"jump","clearKerberos":true,"auth":{"type":"agent"}
    }]}));
    let updated = cli.saved();
    assert_eq!(updated.proxy_chain[0].auth, SavedAuth::Agent);
    assert_eq!(updated.auth.shared_credential_id(), Some("team"));
}

#[test]
fn connections_switch_shared_logins_on_the_target() {
    let cli = IsolatedCli::new();
    let path = cli.path();
    let mut store = ConnectionStore::load(&path).unwrap();
    let first = store
        .save_ssh_login_credential(None, "Team", SavedAuth::Agent, None)
        .unwrap();
    let second = store
        .save_ssh_login_credential(None, "Deploy", SavedAuth::Agent, None)
        .unwrap();
    cli.write(&[
        "create",
        "--name",
        "Target",
        "--host",
        "server.test",
        "--user",
        "user",
        "--auth",
        "login-credential",
        "--login-credential",
        "team",
        "--yes",
    ]);
    let created = cli.saved();
    assert_eq!(created.auth.shared_credential_id(), Some(first.id.as_str()));
    let switch = |query: &str, write| {
        cli.write(&[
            "edit",
            "Target",
            "--auth",
            "login-credential",
            "--login-credential",
            query,
            write,
        ])
    };
    let preview = switch(&second.id, "--dry-run");
    assert_eq!(
        preview["changes"],
        json!([{
            "action": "editLoginCredential", "target": created.id, "before": first.id, "after": second.id
        }])
    );
    assert_eq!(cli.saved().auth, created.auth);
    switch(&second.id, "--yes");
    assert_eq!(
        cli.saved().auth.shared_credential_id(),
        Some(second.id.as_str())
    );
    assert_eq!(switch(&second.id, "--yes")["changes"], json!([]));

    cli.write(&[
        "edit", "Target", "--host", "new.test", "--user", "other", "--port", "2222", "--yes",
    ]);
    let moved = cli.saved();
    assert_eq!(
        (moved.host.as_str(), moved.username.as_str(), moved.port),
        ("new.test", "other", 2222)
    );
    assert_eq!(moved.auth.shared_credential_id(), Some(second.id.as_str()));

    assert!(
        cli.show()
            .contains(&format!("auth: login-credential ({})", second.id))
    );
    let policy = json!({"type": "kerberos_preferred", "server_identity": "host@test",
        "delegate_credentials": true, "fallback": {"type": "login_credential", "credential": "Deploy"}});
    cli.edit_spec(json!({"auth": policy}));
    assert_eq!(
        cli.saved().auth.gssapi_options(),
        Some((Some("host@test"), true))
    );
    switch("Team", "--yes");
    let rebound = cli.saved();
    assert_eq!(rebound.auth.shared_credential_id(), Some(first.id.as_str()));
    assert_eq!(
        rebound.auth.gssapi_options(),
        Some((Some("host@test"), true))
    );
    let fallback = cli.write(&["edit", "Target", "--auth", "agent", "--yes"]);
    assert_eq!(fallback["changes"][0]["action"], "editKerberosFallback");
    assert_eq!(cli.saved().auth.conventional_fallback(), &SavedAuth::Agent);
    assert!(cli.show().contains("kerberos-preferred (fallback: Agent)"));
    let clear = cli.write(&["edit", "Target", "--clear-kerberos", "--dry-run"]);
    assert_eq!(
        clear["changes"],
        json!([{
            "action": "editKerberos", "target": created.id,
            "before": "host@test (delegate=true)", "after": null
        }])
    );
    cli.write(&["edit", "Target", "--clear-kerberos", "--yes"]);
    assert_eq!(cli.saved().auth, SavedAuth::Agent);
    let store = ConnectionStore::load_read_only(&path).unwrap();
    for credential in [first, second] {
        assert_eq!(
            store.ssh_login_credential(&credential.id),
            Some(&credential)
        );
    }
}

#[test]
fn connections_distinguish_empty_password_and_save_same_method_path_edits() {
    let cli = IsolatedCli::new();
    cli.create_target();
    let set_auth = |method| cli.write(&["edit", "Target", "--auth", method, "--yes"]);
    let prompt = SavedAuth::Password {
        empty_password: false,
        keychain_id: None,
        plaintext_password: None,
    };
    set_auth("password");
    assert_eq!(cli.saved().auth, prompt);
    set_auth("empty-password");
    assert!(cli.show().contains("auth: empty-password"));
    assert_eq!(
        cli.saved().auth,
        SavedAuth::Password {
            empty_password: true,
            keychain_id: None,
            plaintext_password: None,
        }
    );
    set_auth("password");
    assert_eq!(cli.saved().auth, prompt);
    for key in ["id_test", "id_next"] {
        cli.write(&[
            "edit",
            "Target",
            "--auth",
            "key",
            "--key-path",
            key,
            "--yes",
        ]);
        assert_eq!(cli.saved().auth.key_path(), Some(key));
    }
    for cert in ["id_cert.pub", "updated.pub"] {
        cli.write(&[
            "edit",
            "Target",
            "--auth",
            "certificate",
            "--key-path",
            "id_cert",
            "--cert-path",
            cert,
            "--yes",
        ]);
        let saved = cli.saved().auth;
        assert_eq!(
            (saved.key_path(), saved.cert_path()),
            (Some("id_cert"), Some(cert))
        );
    }
    set_auth("agent");
    assert_eq!(cli.saved().auth, SavedAuth::Agent);
}
