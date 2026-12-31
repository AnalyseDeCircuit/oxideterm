// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::form_state::{
    NewConnectionField, NewConnectionForm as Form, NewConnectionTransport,
    refresh_connection_timeout_seconds,
};
use crate::login_actions::LoginEditor;
use crate::session_manager::{SessionManagerOpenTarget as Target, saved_catalog_profile_form};
use anyhow::{Context as _, Result, ensure};
use oxideterm_connections::{ConnectionStore, LocalTerminalProfile};
use oxideterm_i18n::I18n;
use std::collections::{BTreeSet, HashSet};
use zeroize::Zeroize;

pub fn local_form(profile: LocalTerminalProfile, i18n: &I18n) -> Form {
    let mut form = Form::default();
    form.transport = NewConnectionTransport::LocalTerminal;
    form.local_profile_id = Some(profile.id);
    form.name = profile.name;
    form.icon = profile.icon.unwrap_or_default();
    form.color = profile.color.unwrap_or_default();
    form.icon_background_color = profile.icon_background_color.unwrap_or_default();
    form.local_shell_id = profile.shell_id;
    form.local_executable = profile.executable.unwrap_or_default();
    form.local_args = oxideterm_connections::format_local_terminal_args(&profile.args);
    form.local_cwd = profile.cwd.unwrap_or_default();
    form.pre_connect_command = profile.pre_connect_command.unwrap_or_default();
    form.terminal = profile.terminal;
    form.group = profile
        .group
        .unwrap_or_else(|| i18n.t("ssh.form.ungrouped"));
    form
}

// Only persisted editor controls take part in comparison. Identity, draft
// focus, discovery results and protected-store ownership stay per target.
macro_rules! profile_fields {
    ($visit:ident) => {
        $visit!(blank;
            name, host, port, username, group, tunnel_startup, notes, icon, color, icon_background_color, tags,
            local_executable, local_args, local_cwd, local_shell_id, shared_credential_id, totp_credential_id,
            key_path, managed_key_id, cert_path, identity_agent, agent_forwarding_socket,
            gssapi_enabled, gssapi_server_identity, gssapi_delegate_credentials,
            empty_password, save_password, password, passphrase, proxy_command,
            proxy_command_enabled, upstream_proxy_host, upstream_proxy_port, upstream_proxy_username,
            upstream_proxy_password, upstream_proxy_no_proxy, upstream_proxy_remote_dns,
            connect_timeout_seconds_text, keep_alive_interval_seconds_text, keep_alive_count_max_text,
            agent_forwarding, legacy_ssh_compatibility, remote_env_detection,
            dedicated_new_terminal_connection, sftp_initial_remote_path,
            post_connect_command, pre_connect_command, default_project_directory,
            x11_forwarding.enabled, ssh_tools.sftp, ssh_tools.ide, ssh_tools.port_forwarding,
            ssh_tools.drill_down, ssh_tools.host_tools, terminal.term_type, terminal.emulation_mode,
            terminal.encoding, terminal.backspace_sequence, terminal.delete_sequence,
            terminal.semantic_scheme, terminal.highlight_rule_set,
            ftp_tls, serial_port_path, serial_baud_rate, serial_profile_name, telnet_profile_name,
            ble.profile_name, ble.mtu, ble.local_echo, ble.write_without_response,
            container.shell, container.exec_user, container.exec_workdir, container.custom_command,
            container.debug_image, mosh_server_executable, mosh_udp_host,
            mosh_udp_port, mosh_locale, et_port, et_host_override, et_server_executable, et_server_fifo,
            et_disconnect_timeout_secs, et_tunnels, et_reverse_tunnels, et_jumphost_host,
            et_jumphost_ssh_port, et_jumphost_et_port, et_jumphost_username, et_jumphost_password,
            et_jumphost_key_path, et_jumphost_key_passphrase, et_jumphost_server_executable,
            et_jumphost_server_fifo, et_jumphost_enabled,
            remote_desktop_read_only, remote_desktop_ssh_gateway_connection_id,
            rdp_domain, rdp_shared_folder, rdp_shared_folder_writable, spice_tls_port_text,
            remote_desktop_session_options.video_decode, remote_desktop_session_options.clipboard.text,
            remote_desktop_session_options.clipboard.images, remote_desktop_session_options.clipboard.files,
            remote_desktop_session_options.audio.playback, remote_desktop_session_options.audio.capture,
            remote_desktop_session_options.display.use_all_monitors,
            remote_desktop_session_options.display.default_resolution,
            remote_desktop_session_options.keyboard.modifier_preset,
            remote_desktop_session_options.rdp.alternate_shell, remote_desktop_session_options.rdp.work_dir,
            remote_desktop_session_options.rdp.negotiate_kerberos,
            remote_desktop_session_options.rdp.redirect_printer,
            remote_desktop_session_options.rdp.disable_graphics_pipeline,
            remote_desktop_session_options.vnc.route_address, remote_desktop_session_options.vnc.repeater_id,
            remote_desktop_session_options.vnc.disable_extended_clipboard,
            remote_desktop_session_options.spice.host_subject, remote_desktop_session_options.spice.ca_cert_pem,
            remote_desktop_session_options.spice.tls_ciphers, remote_desktop_session_options.spice.proxy,
            remote_desktop_session_options.spice.disable_wallpaper,
            remote_desktop_session_options.spice.disable_font_smooth,
            remote_desktop_session_options.spice.disable_animation,
            remote_desktop_session_options.spice.usb_redirection, remote_desktop_session_options.spice.smartcard,
            standalone_sftp_secondary.shared_credential_id, standalone_sftp_secondary.host,
            standalone_sftp_secondary.port, standalone_sftp_secondary.username,
            standalone_sftp_secondary.password, standalone_sftp_secondary.empty_password,
            standalone_sftp_secondary.key_path, standalone_sftp_secondary.managed_key_id,
            standalone_sftp_secondary.cert_path, standalone_sftp_secondary.passphrase,
            standalone_sftp_secondary.gssapi_enabled, standalone_sftp_secondary.gssapi_server_identity,
            standalone_sftp_secondary.gssapi_delegate_credentials, standalone_sftp_secondary.save_password,
            standalone_sftp_secondary.identity_agent, standalone_sftp_secondary.legacy_ssh_compatibility,
            standalone_sftp_secondary.connect_timeout_seconds_text, standalone_sftp_secondary.initial_remote_path,
            standalone_sftp_secondary.proxy_command_enabled, standalone_sftp_secondary.proxy_command,
            standalone_sftp_secondary.upstream_proxy_host, standalone_sftp_secondary.upstream_proxy_port,
            standalone_sftp_secondary.upstream_proxy_username, standalone_sftp_secondary.upstream_proxy_password,
            standalone_sftp_secondary.upstream_proxy_remote_dns, standalone_sftp_secondary.upstream_proxy_no_proxy,
            proxy_hops, standalone_sftp_secondary.proxy_hops
        );
        $visit!(choice;
            auth_tab, upstream_proxy_policy, upstream_proxy_protocol, upstream_proxy_auth,
            ssh_algorithms.kex, ssh_algorithms.host_key, ssh_algorithms.cipher,
            ssh_algorithms.mac, ssh_algorithms.compression, ssh_channel_strategy,
            sftp_on_connect_policy, x11_forwarding.mode, x11_forwarding.untrusted_timeout_seconds,
            terminal.session_log_policy, terminal.bell_policy, ftp_passive_mode,
            standalone_sftp_transfer_mode, standalone_sftp_secondary.auth_tab,
            standalone_sftp_secondary.upstream_proxy_policy, standalone_sftp_secondary.upstream_proxy_protocol,
            standalone_sftp_secondary.upstream_proxy_auth, standalone_sftp_secondary.ssh_algorithms,
            telnet_input_line_ending, telnet_output_line_ending, serial_data_bits, serial_stop_bits,
            serial_parity, serial_flow_control, ble.input_line_ending, ble.output_line_ending,
            ble.send_mode, ble.display_mode, container.launch_mode, mosh_ip_family, mosh_prediction,
            et_ip_family, et_jumphost_auth_tab, remote_desktop_session_options.rdp.network_profile,
            remote_desktop_session_options.vnc.route, remote_desktop_session_options.vnc.depth,
            remote_desktop_session_options.vnc.security_policy, remote_desktop_session_options.vnc.session_mode,
            remote_desktop_session_options.vnc.image_quality, remote_desktop_session_options.vnc.compression,
            remote_desktop_session_options.spice.image_compression, remote_desktop_session_options.spice.video_codec
        );
    }
}

macro_rules! key {
    ($first:ident $(.$part:ident)*) => {concat!(stringify!($first) $(,".", stringify!($part))*)};
}

pub(crate) type Fields = BTreeSet<&'static str>;

fn difference(left: &Form, right: &Form) -> Fields {
    let mut keys = Fields::new();
    macro_rules! compare {
        ($kind:ident; $($($field:ident).+),+) => {$(
            if left.$($field).+ != right.$($field).+ {
                keys.insert(key!($($field).+));
            }
        )+};
    }
    profile_fields!(compare);
    if !same_steps(&left.login_editor, &right.login_editor) {
        keys.insert("login_editor");
    }
    keys
}

fn same_steps(a: &LoginEditor, b: &LoginEditor) -> bool {
    a.enabled == b.enabled
        && a.timeout == b.timeout
        && a.steps.len() == b.steps.len()
        && a.steps.iter().zip(&b.steps).all(|(a, b)| {
            a.expect == b.expect
                && a.regex == b.regex
                && a.text == b.text
                && a.enter == b.enter
                && a.template == b.template
                && a.check_history == b.check_history
                && a.lookback == b.lookback
                && a.history == b.history
                && a.credential_id.is_some() == b.credential_id.is_some()
                && a.batch_credentials == b.batch_credentials
        })
}

fn copy_fields(to: &mut Form, from: &Form, keys: &Fields) {
    macro_rules! scrub {
        ($($($field:ident).+),+) => {$(
            if keys.contains(key!($($field).+)) { to.$($field).+.zeroize(); }
        )+};
    }
    scrub!(
        password,
        passphrase,
        proxy_command,
        upstream_proxy_password,
        et_jumphost_password,
        et_jumphost_key_passphrase,
        standalone_sftp_secondary.password,
        standalone_sftp_secondary.passphrase,
        standalone_sftp_secondary.proxy_command,
        standalone_sftp_secondary.upstream_proxy_password
    );
    macro_rules! copy {
        ($kind:ident; $($($field:ident).+),+) => {$(
            if keys.contains(key!($($field).+)) {
                to.$($field).+.clone_from(&from.$($field).+);
            }
        )+};
    }
    profile_fields!(copy);
    if keys.contains("login_editor") {
        to.login_editor = from.login_editor.clone();
    }
    use NewConnectionField::*;
    for field in [
        ConnectTimeoutSeconds,
        KeepAliveIntervalSeconds,
        KeepAliveCountMax,
        StandaloneSftpSecondaryConnectTimeoutSeconds,
    ] {
        refresh_connection_timeout_seconds(to, field);
    }
    if keys.contains("password") {
        to.password_loaded = true;
        to.password_from_store = false;
    }
}

fn placeholders(form: &mut Form, mixed: &Fields) {
    macro_rules! clear {
        (blank; $($($field:ident).+),+) => {$(
            if mixed.contains(key!($($field).+)) { form.$($field).+ = Default::default(); }
        )+};
        (choice; $($($field:ident).+),+) => {};
    }
    profile_fields!(clear);
    if mixed.contains("login_editor") {
        form.login_editor = LoginEditor::default();
    }
    // Shared drafts must never reveal the first target's private password.
    form.saved_password_keychain_id = None;
    form.password_loaded = true;
    form.standalone_sftp_secondary.password_keychain_id = None;
    form.et_jumphost_saved_password_keychain_id = None;
    form.totp_picker_expanded |= mixed.contains("totp_credential_id");
    form.field_focused = false;
    form.selected_field = None;
}

fn profile(store: &ConnectionStore, target: &Target, i18n: &I18n) -> Option<Form> {
    match target {
        Target::Connection(id) => {
            let saved = store.get(id)?;
            let mut f = crate::configuration::form_from_saved_connection(saved, None);
            crate::configuration::restore_legacy_jump_host_in_form(&mut f, saved, store);
            f.saved_identity = store.saved_ssh_identity(id);
            Some(f)
        }
        Target::Ftp(id) => {
            let mut form = Form::default();
            crate::views::ftp::populate_ftp_draft(&mut form, store.get_ftp_profile(id)?.clone());
            Some(form)
        }
        Target::LocalTerminal(id) => Some(local_form(
            store
                .local_terminal_profiles()
                .iter()
                .find(|p| &p.id == id)?
                .clone(),
            i18n,
        )),
        _ => saved_catalog_profile_form(store, target, i18n),
    }
}

pub struct BatchEdit {
    pub(crate) targets: Vec<Target>,
    // The store's snapshot is copy-on-write. Build one transient form at a
    // time on save, never one live editor per target.
    snapshot: ConnectionStore,
    tunnels: Vec<oxideterm_forwarding::PersistedForward>,
    initial: Form,
    mixed: Fields,
    assigned: Fields,
    pub(crate) credential_rows: Vec<(String, String, Vec<oxideterm_terminal::login::Credential>)>,
    pub(crate) confirmation: Option<Fields>,
    pub(crate) confirmed: bool,
}

fn collect_credentials(draft: &mut LoginEditor, source: &LoginEditor, id: &str) {
    for (dest, old) in draft.steps.iter_mut().zip(&source.steps) {
        if let Some(ref key) = old.credential_id {
            dest.credential_id = Some(String::new());
            dest.batch_credentials.insert(id.to_owned(), key.clone());
        }
    }
}

pub fn open(store: &ConnectionStore, targets: Vec<Target>, i18n: &I18n) -> Option<Form> {
    let first = targets.first()?;
    if targets
        .iter()
        .any(|t| std::mem::discriminant(t) != std::mem::discriminant(first))
    {
        return None;
    }
    let mut draft = profile(store, first, i18n)?;
    let mut initial = profile(store, first, i18n)?;
    let mut mixed = Fields::new();
    let mut credential_rows = Vec::new();
    let mut keys_only = true;
    let mut secondary_keys_only = true;
    for target in &targets {
        let other = profile(store, target, i18n)?;
        if other.transport != draft.transport {
            return None;
        }
        mixed.extend(difference(&initial, &other));
        use crate::form_state::{SshAuthFamily, auth_family_from_tab};
        keys_only &= auth_family_from_tab(other.auth_tab) == SshAuthFamily::Key
            && other.shared_credential_id.is_none();
        secondary_keys_only &=
            auth_family_from_tab(other.standalone_sftp_secondary.auth_tab) == SshAuthFamily::Key;
        if let Target::Connection(id) = target {
            collect_credentials(&mut draft.login_editor, &other.login_editor, id);
            credential_rows.push((
                id.clone(),
                other.name.clone(),
                other.login_editor.credentials.clone(),
            ));
        }
    }
    if mixed.contains("shared_credential_id") {
        mixed.insert("auth_tab");
    }
    if mixed.contains("standalone_sftp_secondary.shared_credential_id") {
        mixed.insert("standalone_sftp_secondary.auth_tab");
    }
    if keys_only && mixed.contains("auth_tab") {
        mixed.insert("key_sources");
    }
    if secondary_keys_only && mixed.contains("standalone_sftp_secondary.auth_tab") {
        mixed.insert("secondary_key_sources");
    }
    for step in &mut draft.login_editor.steps {
        step.batch_original = true;
    }
    initial.login_editor = draft.login_editor.clone();
    placeholders(&mut draft, &mixed);
    placeholders(&mut initial, &mixed);
    draft.batch_edit = Some(Box::new(BatchEdit {
        targets,
        tunnels: vec![],
        snapshot: store.clone(),
        initial,
        mixed,
        assigned: Fields::new(),
        credential_rows,
        confirmed: false,
        confirmation: None,
    }));
    Some(draft)
}

use crate::session_manager::SessionManagerSelectionTarget as Selection;

pub(crate) fn selection(
    store: &ConnectionStore,
    items: &HashSet<Selection>,
) -> Option<Vec<Target>> {
    let first = items.iter().next()?;
    let mut targets = Vec::with_capacity(items.len());
    let mut ordered: Vec<_> = items.iter().collect();
    ordered.sort_by_cached_key(|item| item.order_key());
    for item in ordered {
        if std::mem::discriminant(first) != std::mem::discriminant(item) {
            return None;
        }
        targets.push(match item {
            Selection::Plugin(id) => {
                let Selection::Plugin(first) = first else {
                    return None;
                };
                let get = |id: &String| store.plugin_profiles().iter().find(|p| &p.id == id);
                let (a, b) = (get(first)?, get(id)?);
                if a.plugin_id != b.plugin_id || a.type_id != b.type_id {
                    return None;
                }
                Target::Plugin(id.clone())
            }
            Selection::RemoteDesktop(id) => {
                let Selection::RemoteDesktop(first) = first else {
                    return None;
                };
                if store.get_remote_desktop_profile(first)?.protocol
                    != store.get_remote_desktop_profile(id)?.protocol
                {
                    return None;
                }
                Target::RemoteDesktop(id.clone())
            }
            Selection::Tunnel(id) => Target::Tunnel(id.clone()),
            Selection::Connection(id) => Target::Connection(id.clone()),
            Selection::Serial(id) => Target::Serial(id.clone()),
            Selection::Container(id) => Target::Container(id.clone()),
            Selection::Ble(id) => Target::Ble(id.clone()),
            Selection::LocalTerminal(id) => Target::LocalTerminal(id.clone()),
            Selection::Telnet(id) => Target::Telnet(id.clone()),
            Selection::Ftp(id) => Target::Ftp(id.clone()),
            Selection::Mosh(id) => Target::Mosh(id.clone()),
            Selection::Et(id) => Target::Et(id.clone()),
            Selection::StandaloneSftp(id) => Target::StandaloneSftp(id.clone()),
            // SQLite profiles have a single-item editor but no batch save handler.
            Selection::Sqlite(id) if items.len() == 1 => Target::Sqlite(id.clone()),
            Selection::Sqlite(_) => return None,
        });
    }
    Some(targets)
}

const AUTH: &[&str] = &[
    "auth_tab",
    "shared_credential_id",
    "key_path",
    "managed_key_id",
    "cert_path",
    "password",
    "save_password",
    "empty_password",
    "passphrase",
    "gssapi_enabled",
    "gssapi_server_identity",
    "gssapi_delegate_credentials",
    "identity_agent",
];
const ENDPOINT: &[&str] = &["host", "port", "username"];
const SECONDARY: &str = "standalone_sftp_secondary.";

fn member(group: &str, field: &str) -> bool {
    group == field
        || match group {
            "container.selection" => field == "container.pod_container",
            "auth_tab" => AUTH.contains(&field),
            "standalone_sftp_secondary.auth_tab" => field
                .strip_prefix(SECONDARY)
                .is_some_and(|k| AUTH.contains(&k)),
            "upstream_proxy_policy" => field.starts_with("upstream_proxy_"),
            "standalone_sftp_secondary.upstream_proxy_policy" => {
                field.starts_with("standalone_sftp_secondary.upstream_proxy_")
            }
            "standalone_sftp_transfer_mode" => field.starts_with(SECONDARY),
            "et_jumphost_enabled" => field.starts_with("et_jumphost_"),
            _ => false,
        }
}

impl Form {
    pub(crate) fn batch_changes(&self) -> Fields {
        let Some(batch) = self.batch_edit.as_ref() else {
            return Fields::new();
        };
        let mut keys = difference(&batch.initial, self);
        keys.extend(&batch.assigned);
        if !self.et_jumphost_enabled {
            keys.retain(|k| !k.starts_with("et_jumphost_") || *k == "et_jumphost_enabled");
        }
        for (prefix, custom) in [
            (
                "",
                self.upstream_proxy_policy
                    == crate::form_state::NewConnectionUpstreamProxyPolicy::Custom,
            ),
            (
                SECONDARY,
                self.standalone_sftp_secondary.upstream_proxy_policy
                    == crate::form_state::NewConnectionUpstreamProxyPolicy::Custom,
            ),
        ] {
            if !custom {
                keys.retain(|k| {
                    k.strip_prefix(prefix).is_none_or(|field| {
                        !field.starts_with("upstream_proxy_") || field == "upstream_proxy_policy"
                    })
                });
            }
        }
        if self.standalone_sftp_transfer_mode
            == oxideterm_connections::StandaloneSftpTransferMode::LocalRemote
        {
            keys.retain(|k| !k.starts_with(SECONDARY));
        }
        keys
    }
    pub(crate) fn batch_changed(&self, key: &str) -> bool {
        let Some(b) = self.batch_edit.as_ref() else {
            return false;
        };
        if b.assigned.contains(key) {
            return true;
        }
        macro_rules! changed {
            ($kind:ident; $($($field:ident).+),+) => {$(
                if key==key!($($field).+){return self.$($field).+!=b.initial.$($field).+;}
            )+};
        }
        profile_fields!(changed);
        key == "login_editor" && !same_steps(&self.login_editor, &b.initial.login_editor)
    }
    pub(crate) fn mixed(&self, key: &str) -> bool {
        self.batch_edit
            .as_ref()
            .is_some_and(|b| b.mixed.contains(key) && !self.batch_changed(key))
    }
    pub(crate) fn assign(&mut self, key: &'static str) {
        if let Some(b) = self.batch_edit.as_mut()
            && (b.mixed.contains(key)
                || matches!(
                    key,
                    "container.selection" | "container.pod_container" | "ble.selection"
                ))
        {
            if key == "container.selection" {
                // A pin belongs to the selected pod, never to the previous row.
                b.assigned.remove("container.pod_container");
            }
            if b.assigned.insert(key) && key == "container.pod_container" {
                // The initial pin arrives asynchronously, after the batch snapshot.
                b.initial
                    .container
                    .pod_container
                    .clone_from(&self.container.pod_container);
            }
        }
    }
    pub(crate) fn discard_auth_secrets(&mut self, secondary: bool) {
        if self.batch_edit.is_none() {
            return;
        }
        if secondary {
            let s = &mut self.standalone_sftp_secondary;
            s.password.zeroize();
            s.passphrase.zeroize();
            s.password_visible = false;
            s.passphrase_visible = false;
        } else {
            self.password.zeroize();
            self.passphrase.zeroize();
            self.password_visible = false;
            self.passphrase_visible = false;
        }
    }

    pub(crate) fn undo_batch(&mut self, group: &str) {
        let Some(mut batch) = self.batch_edit.take() else {
            return;
        };
        // Selecting a credential also changes the authentication method and
        // clears key material. Undo the entire group, not only the picker ID.
        let group = match group {
            "shared_credential_id" => "auth_tab",
            "standalone_sftp_secondary.shared_credential_id" => {
                "standalone_sftp_secondary.auth_tab"
            }
            other => other,
        };
        if group == "auth_tab" {
            self.login_credential_awaits_endpoint = batch.initial.login_credential_awaits_endpoint;
            self.password_visible = false;
            self.passphrase_visible = false;
        } else if group == "standalone_sftp_secondary.auth_tab" {
            self.standalone_sftp_secondary
                .login_credential_awaits_endpoint = batch
                .initial
                .standalone_sftp_secondary
                .login_credential_awaits_endpoint;
            self.standalone_sftp_secondary.password_visible = false;
            self.standalone_sftp_secondary.passphrase_visible = false;
        }
        // Unlike submission, Undo must also restore inactive members of the group.
        let mut keys = difference(&batch.initial, self);
        keys.extend(&batch.assigned);
        keys.retain(|key| member(group, key));
        batch.assigned.retain(|key| !member(group, key));
        copy_fields(self, &batch.initial, &keys);
        if group == "container.selection" {
            self.container.invalidate_details();
            self.container.selected_container_index = None;
            self.container.pod_container = None;
        } else if keys.contains("container.pod_container") {
            self.container
                .pod_container
                .clone_from(&batch.initial.container.pod_container);
        }
        self.error = None;
        self.field_focused = false;
        self.selected_field = None;
        self.batch_edit = Some(batch);
    }

    pub(crate) fn batch_label(&self, i18n: &I18n, key: &str) -> Option<String> {
        Some(i18n.t(key).replace(
            "{{count}}",
            &self.batch_edit.as_ref()?.targets.len().to_string(),
        ))
    }
}

pub(crate) fn auth_edited(keys: &Fields) -> bool {
    keys.iter().any(|k| AUTH.contains(k))
}

fn overlaps(key: &str, other: &str) -> bool {
    // The two endpoints protect separate credentials but obey the same rules.
    if let (Some(left), Some(right)) = (key.strip_prefix(SECONDARY), other.strip_prefix(SECONDARY))
    {
        return overlaps(left, right);
    }
    key == other
        || [
            "auth_tab",
            "upstream_proxy_policy",
            "standalone_sftp_secondary.auth_tab",
            "standalone_sftp_secondary.upstream_proxy_policy",
            "et_jumphost_enabled",
        ]
        .iter()
        .any(|g| member(g, key) && member(g, other))
        || (ENDPOINT.contains(&key)
            && (ENDPOINT.contains(&other) || AUTH.contains(&other) || other == "login_editor"))
        || (ENDPOINT.contains(&other) && (AUTH.contains(&key) || key == "login_editor"))
        || (key == "standalone_sftp_transfer_mode" && other.starts_with(SECONDARY))
        || (other == "standalone_sftp_transfer_mode" && key.starts_with(SECONDARY))
}

fn proxy_secrets_unchanged(before: &Form, current: &Form, keys: &Fields) -> bool {
    keys.iter().all(|key| {
        if let Some(field) = key.strip_prefix(SECONDARY) {
            let a = &before.standalone_sftp_secondary;
            let b = &current.standalone_sftp_secondary;
            (!field.starts_with("upstream_proxy_")
                || a.upstream_proxy_password_keychain_id == b.upstream_proxy_password_keychain_id)
                && (!field.starts_with("proxy_command")
                    || a.proxy_command_keychain_id == b.proxy_command_keychain_id)
        } else if *key == "standalone_sftp_transfer_mode" {
            let a = &before.standalone_sftp_secondary;
            let b = &current.standalone_sftp_secondary;
            a.upstream_proxy_password_keychain_id == b.upstream_proxy_password_keychain_id
                && a.proxy_command_keychain_id == b.proxy_command_keychain_id
        } else {
            (!key.starts_with("upstream_proxy_")
                || before.upstream_proxy_password_keychain_id
                    == current.upstream_proxy_password_keychain_id)
                && (!key.starts_with("proxy_command")
                    || before.proxy_command_keychain_id == current.proxy_command_keychain_id)
        }
    })
}

fn removed_hop(
    before: &[crate::form_state::NewConnectionProxyHop],
    after: &[crate::form_state::NewConnectionProxyHop],
) -> bool {
    // Count duplicate destinations separately. Reordering a route is not a removal.
    let mut remaining = after.iter().collect::<Vec<_>>();
    for hop in before {
        let Some(index) = remaining.iter().position(|next| {
            hop.host.trim() == next.host.trim()
                && hop.port.trim() == next.port.trim()
                && hop.username.trim() == next.username.trim()
                && hop.saved_connection_id == next.saved_connection_id
        }) else {
            return true;
        };
        remaining.swap_remove(index);
    }
    false
}

fn same_credentials(left: &LoginEditor, right: &LoginEditor) -> bool {
    left.steps
        .iter()
        .map(|s| &s.credential_id)
        .eq(right.steps.iter().map(|s| &s.credential_id))
}

fn changed_endpoint(old: &Form, new: &Form) -> bool {
    old.host.trim() != new.host.trim()
        || old.username.trim() != new.username.trim()
        || old.port.trim().parse::<u16>().ok() != new.port.trim().parse::<u16>().ok()
}

impl BatchEdit {
    pub(crate) fn merge(
        &self,
        store: &ConnectionStore,
        target: &Target,
        draft: &Form,
        keys: &Fields,
        losses: &mut Fields,
        i18n: &I18n,
    ) -> Result<Option<Form>> {
        let conflict = || i18n.t("sessionManager.batch.conflict");
        let before = profile(&self.snapshot, target, i18n).with_context(conflict)?;
        let old = profile(store, target, i18n).with_context(conflict)?;
        let delta = difference(&before, &old);
        ensure!(
            old.transport == before.transport
                && proxy_secrets_unchanged(&before, &old, keys)
                && !delta
                    .iter()
                    .any(|field| keys.iter().any(|key| overlaps(key, field)))
                && (!keys.contains("login_editor")
                    || same_credentials(&before.login_editor, &old.login_editor))
                && (!keys.iter().any(|key| AUTH.contains(key))
                    || old.saved_password_keychain_id == before.saved_password_keychain_id),
            "{}",
            conflict()
        );
        // Form controls omit protected passphrase references. Recheck the
        // affected saved auth even when the visible key path has not changed.
        let primary = keys
            .iter()
            .any(|key| AUTH.contains(key) || ENDPOINT.contains(key));
        match target {
            Target::Ble(id) if keys.contains("ble.selection") => {
                // The form only carries live scan results, not the full saved identity.
                let a = self
                    .snapshot
                    .ble_profiles()
                    .iter()
                    .find(|p| p.id == *id)
                    .with_context(conflict)?;
                let b = store
                    .ble_profiles()
                    .iter()
                    .find(|p| p.id == *id)
                    .with_context(conflict)?;
                ensure!(
                    a.adapter_mac == b.adapter_mac
                        && a.device_mac == b.device_mac
                        && a.device_name == b.device_name
                        && a.platform_identifier == b.platform_identifier
                        && a.service_uuid == b.service_uuid,
                    "{}",
                    conflict()
                );
            }
            Target::Container(id)
                if keys.contains("container.selection")
                    || keys.contains("container.pod_container") =>
            {
                let a = self
                    .snapshot
                    .get_container_profile(id)
                    .with_context(conflict)?;
                let b = store.get_container_profile(id).with_context(conflict)?;
                ensure!(
                    a.engine == b.engine
                        && a.container_name == b.container_name
                        && a.namespace == b.namespace
                        && a.pod_container == b.pod_container,
                    "{}",
                    conflict()
                );
            }
            Target::Et(id) => {
                let a = self.snapshot.get_et_profile(id).with_context(conflict)?;
                let b = store.get_et_profile(id).with_context(conflict)?;
                ensure!(
                    (!primary || a.auth == b.auth)
                        && (!keys.iter().any(|key| key.starts_with("et_jumphost_"))
                            || a.jumphost.as_ref().map(|jump| &jump.auth)
                                == b.jumphost.as_ref().map(|jump| &jump.auth)),
                    "{}",
                    conflict()
                );
            }
            Target::Mosh(id) if primary => {
                ensure!(
                    self.snapshot
                        .get_mosh_profile(id)
                        .with_context(conflict)?
                        .auth
                        == store.get_mosh_profile(id).with_context(conflict)?.auth,
                    "{}",
                    conflict()
                );
            }
            Target::StandaloneSftp(id) => {
                let a = self
                    .snapshot
                    .get_standalone_sftp_profile(id)
                    .with_context(conflict)?;
                let b = store
                    .get_standalone_sftp_profile(id)
                    .with_context(conflict)?;
                ensure!(
                    (!primary || a.auth == b.auth)
                        && (!keys
                            .iter()
                            .any(|key| overlaps(key, "standalone_sftp_secondary.auth_tab"))
                            || a.secondary_endpoint.as_ref().map(|endpoint| &endpoint.auth)
                                == b.secondary_endpoint.as_ref().map(|endpoint| &endpoint.auth)),
                    "{}",
                    conflict()
                );
            }
            Target::Connection(id) => {
                let a = self.snapshot.get(id).with_context(conflict)?;
                let b = store.get(id).with_context(conflict)?;
                ensure!(
                    a.created_at == b.created_at
                        && (!primary || a.auth == b.auth)
                        && (!keys.contains("proxy_hops")
                            || a.proxy_chain
                                .iter()
                                .map(|h| &h.auth)
                                .eq(b.proxy_chain.iter().map(|h| &h.auth))
                                && a.options.jump_host == b.options.jump_host)
                        && (!keys.contains("login_editor")
                            || a.privilege_credentials == b.privilege_credentials),
                    "{}",
                    conflict()
                );
            }
            _ => {}
        }
        let mut merged = profile(store, target, i18n).with_context(conflict)?;
        if keys.contains("shared_credential_id")
            || keys.contains("auth_tab") && draft.shared_credential_id.is_none()
        {
            merged.select_login_credential(draft.shared_credential_id.clone());
        }
        if keys.contains("standalone_sftp_secondary.shared_credential_id")
            || keys.contains("standalone_sftp_secondary.auth_tab")
                && draft
                    .standalone_sftp_secondary
                    .shared_credential_id
                    .is_none()
        {
            merged.standalone_sftp_secondary.select_login_credential(
                draft.standalone_sftp_secondary.shared_credential_id.clone(),
            );
        }
        copy_fields(&mut merged, draft, keys);
        if keys.contains("ssh_channel_strategy")
            && merged.ssh_channel_strategy.requires_dedicated_consumers()
        {
            ensure!(
                !delta.contains("agent_forwarding") && !delta.contains("x11_forwarding.enabled"),
                "{}",
                conflict()
            );
            merged.agent_forwarding = false;
            merged.x11_forwarding.enabled = false;
        }
        if keys.contains("ble.selection") {
            ensure!(
                draft.ble.selected_service_uuid.is_some()
                    && draft.ble.selected_device_id.as_ref().is_some_and(|id| {
                        draft.ble.devices.iter().any(|device| &device.id == id)
                    }),
                "{}",
                i18n.t("modals.new_connection.ble_open_failed")
            );
            merged.ble.selected_device_id = draft.ble.selected_device_id.clone();
            merged.ble.selected_service_uuid = draft.ble.selected_service_uuid;
            merged.ble.devices.clone_from(&draft.ble.devices);
            merged.ble.adapters.clone_from(&draft.ble.adapters);
            merged.ble.selected_adapter_index = draft.ble.selected_adapter_index;
        }
        if keys.contains("container.selection") || keys.contains("container.pod_container") {
            ensure!(
                draft
                    .container
                    .selected_container_index
                    .is_some_and(|i| i < draft.container.containers.len()),
                "{}",
                i18n.t("modals.new_connection.container_select_required")
            );
            merged.container.containers = draft.container.containers.clone();
            merged.container.selected_container_index = draft.container.selected_container_index;
            merged.container.pod_container = draft.container.pod_container.clone();
        }
        let endpoint = changed_endpoint(&old, &merged);
        if endpoint && !keys.contains("shared_credential_id") {
            merged.unbind_credential_before_endpoint_edit(NewConnectionField::Host);
        }
        let previous_secondary = &old.standalone_sftp_secondary;
        let secondary = &merged.standalone_sftp_secondary;
        let secondary_changed = previous_secondary.host.trim() != secondary.host.trim()
            || previous_secondary.port.trim().parse::<u16>().ok()
                != secondary.port.trim().parse::<u16>().ok()
            || previous_secondary.username.trim() != secondary.username.trim();
        if !keys.contains("standalone_sftp_secondary.shared_credential_id") && secondary_changed {
            merged.unbind_credential_before_endpoint_edit(
                NewConnectionField::StandaloneSftpSecondaryHost,
            );
        }
        if let Target::Connection(id) = target {
            if keys.contains("login_editor") {
                merged.login_editor.credentials = old.login_editor.credentials.clone();
                for (index, step) in merged.login_editor.steps.iter_mut().enumerate() {
                    if step.credential_id.is_some() {
                        let owned = step.batch_credentials.remove(id);
                        ensure!(
                            merged
                                .login_editor
                                .credentials
                                .iter()
                                .any(|c| Some(&c.id) == owned.as_ref()),
                            "{} · {}",
                            i18n.t("ssh.login_actions.invalid")
                                .replace("{{step}}", &(index + 1).to_string()),
                            i18n.t("ssh.login_actions.credential")
                        );
                        step.credential_id = owned;
                    }
                    step.batch_credentials.clear();
                }
            } else if endpoint
                && store
                    .get(id)
                    .is_some_and(|p| p.options.login_actions.is_some())
            {
                anyhow::bail!("{} · {}", i18n.t("ssh.login_actions.title"), conflict());
            }
        }
        if !keys.contains("ble.selection")
            && !keys.contains("container.selection")
            && !keys.contains("container.pod_container")
            && difference(&old, &merged).is_empty()
            && same_credentials(&old.login_editor, &merged.login_editor)
        {
            return Ok(None);
        }
        if old.et_jumphost_enabled && !merged.et_jumphost_enabled
            || old.remote_desktop_ssh_gateway_connection_id.is_some()
                && merged.remote_desktop_ssh_gateway_connection_id.is_none()
        {
            losses.insert("sessionManager.batch.remove_hops");
        }
        if keys.contains("login_editor") && !old.login_editor.is_empty_draft() {
            // Mixed plans start from a blank editor, so only compare their lengths.
            // For shared plans count surviving originals, including duplicate steps.
            let steps = &merged.login_editor.steps;
            let retained = if self.mixed.contains("login_editor") {
                steps.len()
            } else {
                steps.iter().filter(|step| step.batch_original).count()
            };
            if merged.login_editor.is_empty_draft() || retained < old.login_editor.steps.len() {
                losses.insert("sessionManager.batch.remove_login");
            }
        }
        if removed_hop(&old.proxy_hops, &merged.proxy_hops)
            || removed_hop(
                &old.standalone_sftp_secondary.proxy_hops,
                &merged.standalone_sftp_secondary.proxy_hops,
            )
        {
            losses.insert("sessionManager.batch.remove_hops");
        }
        if old.standalone_sftp_transfer_mode != merged.standalone_sftp_transfer_mode
            && merged.standalone_sftp_transfer_mode
                == oxideterm_connections::StandaloneSftpTransferMode::LocalRemote
        {
            losses.insert("sessionManager.batch.remove_endpoint");
        }
        let secondary = &merged.standalone_sftp_secondary;
        if old.shared_credential_id.is_some() && merged.shared_credential_id.is_none()
            || old.totp_credential_id.is_some() && merged.totp_credential_id.is_none()
            || previous_secondary.shared_credential_id.is_some()
                && secondary.shared_credential_id.is_none()
            || previous_secondary.password_keychain_id.is_some()
                && (!secondary.save_password
                    || secondary.empty_password
                    || secondary_changed && secondary.password.is_empty()
                    || secondary.shared_credential_id.is_some()
                    || previous_secondary.auth_tab != secondary.auth_tab)
            || previous_secondary.proxy_command_enabled && !secondary.proxy_command_enabled
            || previous_secondary
                .upstream_proxy_password_keychain_id
                .is_some()
                && (previous_secondary.upstream_proxy_policy != secondary.upstream_proxy_policy
                    || previous_secondary.upstream_proxy_auth != secondary.upstream_proxy_auth)
            || old.saved_password_keychain_id.is_some()
                && (!merged.save_password
                    || merged.empty_password
                    || old.auth_tab != merged.auth_tab)
            || old.proxy_command_enabled && !merged.proxy_command_enabled
            || old.upstream_proxy_password_keychain_id.is_some()
                && (old.upstream_proxy_policy != merged.upstream_proxy_policy
                    || old.upstream_proxy_auth != merged.upstream_proxy_auth)
        {
            losses.insert("sessionManager.batch.remove_credential");
        }
        Ok(Some(merged))
    }

    pub(crate) fn name(&self, target: &Target, i18n: &I18n) -> String {
        profile(&self.snapshot, target, i18n)
            .map(|f| {
                [
                    &f.name,
                    &f.serial_profile_name,
                    &f.telnet_profile_name,
                    &f.ble.profile_name,
                    &f.host,
                ]
                .into_iter()
                .find(|s| !s.is_empty())
                .cloned()
                .unwrap_or_default()
            })
            .unwrap_or_default()
    }
}

pub fn open_tunnels(
    store: &ConnectionStore,
    targets: Vec<Target>,
    saved: Vec<oxideterm_forwarding::PersistedForward>,
) -> Option<Form> {
    let tunnels = targets
        .iter()
        .map(|target| {
            let Target::Tunnel(id) = target else {
                return None;
            };
            saved.iter().find(|p| &p.id == id).cloned()
        })
        .collect::<Option<Vec<_>>>()?;
    let make = |profile: &oxideterm_forwarding::SshTunnelProfile| {
        let mut f = Form::default();
        f.name = profile.name.clone();
        f.group = profile.group.clone().unwrap_or_default();
        f.tunnel_startup = profile.connect_on_startup;
        f
    };
    let first = tunnels.first()?.tunnel.as_ref()?;
    let mut initial = make(first);
    let mut draft = make(first);
    let mut mixed = Fields::new();
    for row in &tunnels {
        mixed.extend(difference(&initial, &make(row.tunnel.as_ref()?)));
    }
    placeholders(&mut draft, &mixed);
    placeholders(&mut initial, &mixed);
    draft.batch_edit = Some(Box::new(BatchEdit {
        targets,
        tunnels,
        snapshot: store.clone(),
        initial,
        mixed,
        assigned: Fields::new(),
        credential_rows: vec![],
        confirmed: false,
        confirmation: None,
    }));
    Some(draft)
}

pub fn save_tunnels(
    draft: &Form,
    store: &oxideterm_forwarding::SavedForwardStore,
    connections: &ConnectionStore,
    i18n: &I18n,
) -> std::result::Result<(), String> {
    let b = draft
        .batch_edit
        .as_ref()
        .ok_or_else(|| i18n.t("ssh_tunnel.save_failed"))?;
    let name = draft.name.trim();
    if draft.batch_changed("name") && (name.is_empty() || name.contains(['\r', '\n'])) {
        return Err(i18n.t("ssh_tunnel.name_required"));
    }
    let group = (!crate::form_state::connection_group_is_ungrouped(&draft.group, i18n))
        .then(|| draft.group.trim());
    if draft.batch_changed("group")
        && group.is_some_and(|v| oxideterm_connections::validate_group_name(v).is_err())
    {
        return Err(i18n.t("ssh_tunnel.group_invalid"));
    }
    for row in &b.tunnels {
        if row
            .owner_connection_id
            .as_ref()
            .and_then(|id| connections.get(id))
            .is_none()
        {
            return Err(i18n.t("ssh_tunnel.choose_host"));
        }
    }
    store
        .edit_tunnel_profiles(
            &b.tunnels,
            draft.batch_changed("name").then_some(name),
            draft.batch_changed("group").then_some(group),
            draft
                .batch_changed("tunnel_startup")
                .then_some(draft.tunnel_startup),
        )
        .map_err(|e| match e {
            oxideterm_forwarding::SavedForwardError::NotFound(id)
            | oxideterm_forwarding::SavedForwardError::InvalidSnapshot { message: id } => {
                let name = b
                    .tunnels
                    .iter()
                    .find(|p| p.id == id)
                    .and_then(|p| p.tunnel.as_ref())
                    .map(|p| p.name.as_str())
                    .unwrap_or_default();
                format!("{name} · {}", i18n.t("sessionManager.batch.conflict"))
            }
            _ => i18n.t("ssh_tunnel.save_failed"),
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxideterm_connections::{SaveSerialProfileRequest, SaveTelnetProfileRequest};

    #[test]
    fn batch_edit_sftp_undo_restores_hidden_endpoint_and_warns_before_password_loss() {
        use crate::form_state::{NewConnectionSubmitAction, SshAuthTab};
        use oxideterm_connections::{
            SavedAuth, StandaloneSftpEndpoint, StandaloneSftpProfile, StandaloneSftpTransferMode,
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("catalog.json");
        let profiles = ["a", "b"].map(|id| {
            let mut profile =
                StandaloneSftpProfile::new(id, "first.test", 22, "ops", SavedAuth::Agent);
            profile.id = id.into();
            profile.transfer_mode = StandaloneSftpTransferMode::RemoteRemote;
            profile.secondary_endpoint = Some(StandaloneSftpEndpoint::new(
                "second.test",
                22,
                "ops",
                SavedAuth::Password {
                    empty_password: false,
                    keychain_id: Some(format!("saved-{id}")),
                    plaintext_password: None,
                },
            ));
            profile
        });
        std::fs::write(
            &path,
            serde_json::json!({"connections":[], "standalone_sftp_profiles":profiles}).to_string(),
        )
        .unwrap();
        let store = ConnectionStore::load_read_only(&path).unwrap();
        let targets = vec![
            Target::StandaloneSftp("a".into()),
            Target::StandaloneSftp("b".into()),
        ];
        let i18n = I18n::default();
        for (tab, save, empty, host) in [
            (SshAuthTab::Password, true, false, "second.test"),
            (SshAuthTab::Agent, true, false, "second.test"),
            (SshAuthTab::Password, false, false, "second.test"),
            (SshAuthTab::Password, true, true, "second.test"),
            (SshAuthTab::Password, true, false, "replacement.test"),
        ] {
            let mut draft = open(&store, targets.clone(), &i18n).unwrap();
            draft.notes = "keep this edit".into();
            draft.standalone_sftp_secondary.host = "discard.test".into();
            draft.standalone_sftp_transfer_mode = StandaloneSftpTransferMode::LocalRemote;
            draft.undo_batch("standalone_sftp_transfer_mode");
            let secondary = &mut draft.standalone_sftp_secondary;
            assert_eq!(secondary.host, "second.test");
            secondary.host = host.into();
            secondary.auth_tab = tab;
            secondary.save_password = save;
            secondary.empty_password = empty;
            let mut losses = Fields::new();
            let mut merged = draft
                .batch_edit
                .as_ref()
                .unwrap()
                .merge(
                    &store,
                    &targets[1],
                    &draft,
                    &draft.batch_changes(),
                    &mut losses,
                    &i18n,
                )
                .unwrap()
                .unwrap();
            let (request, _, _) = crate::submission::prepare_standalone_sftp_form(
                &mut merged,
                &store,
                &i18n,
                NewConnectionSubmitAction::Save,
            )
            .unwrap();
            let endpoint = request.secondary_endpoint.unwrap();
            assert_eq!(endpoint.host, host);
            assert_eq!(request.notes.as_deref(), Some("keep this edit"));
            if tab == SshAuthTab::Password && save && !empty && host == "second.test" {
                assert!(losses.is_empty());
                assert!(
                    matches!(endpoint.auth, SavedAuth::Password { keychain_id: Some(id), .. } if id == "saved-b")
                );
            } else {
                assert_eq!(
                    losses,
                    Fields::from(["sessionManager.batch.remove_credential"])
                );
                assert!(matches!(
                    endpoint.auth,
                    SavedAuth::Agent
                        | SavedAuth::Password {
                            keychain_id: None,
                            ..
                        }
                ));
            }
        }
    }

    #[test]
    fn batch_edit_sftp_guards_each_endpoint_and_detects_partial_route_removal() {
        use crate::form_state::SshAuthTab;
        use oxideterm_connections::{
            SavedAuth, SavedUpstreamProxyAuth, SavedUpstreamProxyConfig, SavedUpstreamProxyPolicy,
            SavedUpstreamProxyProtocol, StandaloneSftpEndpoint, StandaloneSftpProfile,
            StandaloneSftpTransferMode,
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("catalog.json");
        let key = SavedAuth::Key {
            key_path: "/keys/deploy".into(),
            has_passphrase: false,
            passphrase_keychain_id: None,
            plaintext_passphrase: None,
        };
        let proxy = |slot: &str| SavedUpstreamProxyPolicy::Custom {
            proxy: SavedUpstreamProxyConfig {
                protocol: SavedUpstreamProxyProtocol::Socks5,
                host: "proxy.test".into(),
                port: 1080,
                auth: SavedUpstreamProxyAuth::Password {
                    username: "ops".into(),
                    keychain_id: Some(slot.into()),
                    plaintext_password: None,
                },
                remote_dns: true,
                no_proxy: String::new(),
            },
        };
        let mut row = StandaloneSftpProfile::new("a", "first.test", 22, "ops", key.clone());
        row.id = "a".into();
        row.transfer_mode = StandaloneSftpTransferMode::RemoteRemote;
        row.upstream_proxy = proxy("primary");
        let mut endpoint = StandaloneSftpEndpoint::new("second.test", 22, "ops", key);
        endpoint.upstream_proxy = proxy("secondary");
        endpoint.proxy_chain = ["jump1.test", "jump2.test"]
            .map(|host| {
                serde_json::from_value(serde_json::json!({
                    "host":host, "username":"ops", "auth":{"type":"agent"}
                }))
                .unwrap()
            })
            .to_vec();
        row.secondary_endpoint = Some(endpoint);
        let load = |row: &StandaloneSftpProfile| {
            std::fs::write(
                &path,
                serde_json::json!({
                    "connections":[], "standalone_sftp_profiles":[row]
                })
                .to_string(),
            )
            .unwrap();
            ConnectionStore::load_read_only(&path).unwrap()
        };
        let store = load(&row);
        let target = Target::StandaloneSftp("a".into());
        let i18n = I18n::default();
        let mut draft = open(&store, vec![target.clone()], &i18n).unwrap();
        draft.select_login_credential(Some("shared".into()));
        draft
            .standalone_sftp_secondary
            .select_login_credential(Some("shared".into()));
        draft.undo_batch("shared_credential_id");
        draft.undo_batch("standalone_sftp_secondary.shared_credential_id");
        assert_eq!(draft.auth_tab, SshAuthTab::SshKey);
        assert_eq!(draft.key_path, "/keys/deploy");
        assert_eq!(draft.standalone_sftp_secondary.auth_tab, SshAuthTab::SshKey);
        assert_eq!(draft.standalone_sftp_secondary.key_path, "/keys/deploy");
        assert!(draft.batch_changes().is_empty());
        let merge = |live: &ConnectionStore, draft: &Form| {
            let mut losses = Fields::new();
            draft
                .batch_edit
                .as_ref()
                .unwrap()
                .merge(
                    live,
                    &target,
                    draft,
                    &draft.batch_changes(),
                    &mut losses,
                    &i18n,
                )
                .map(|_| losses)
        };
        draft.standalone_sftp_secondary.proxy_hops.reverse();
        assert!(merge(&store, &draft).unwrap().is_empty());
        draft.standalone_sftp_secondary.proxy_hops.pop();
        assert_eq!(
            merge(&store, &draft).unwrap(),
            Fields::from(["sessionManager.batch.remove_hops"])
        );
        draft.undo_batch("standalone_sftp_secondary.proxy_hops");
        let mut updated = row.clone();
        updated.secondary_endpoint.as_mut().unwrap().host = "elsewhere.test".into();
        let live = load(&updated);
        draft.standalone_sftp_secondary.auth_tab = SshAuthTab::Agent;
        assert_eq!(
            merge(&live, &draft).unwrap_err().to_string(),
            i18n.t("sessionManager.batch.conflict")
        );
        draft.undo_batch("standalone_sftp_secondary.auth_tab");
        updated = row.clone();
        updated.secondary_endpoint.as_mut().unwrap().auth = SavedAuth::Agent;
        draft.standalone_sftp_secondary.username = "new-user".into();
        assert!(merge(&load(&updated), &draft).is_err());
        draft.undo_batch("standalone_sftp_secondary.username");
        updated = row.clone();
        updated.upstream_proxy = proxy("rotated");
        draft.upstream_proxy_host = "other.test".into();
        assert!(merge(&load(&updated), &draft).is_err());
        draft.undo_batch("upstream_proxy_host");
        draft.standalone_sftp_secondary.upstream_proxy_host = "other.test".into();
        assert!(merge(&load(&updated), &draft).unwrap().is_empty());
        row.secondary_endpoint.as_mut().unwrap().upstream_proxy = proxy("rotated");
        assert!(merge(&load(&row), &draft).is_err());
    }

    #[test]
    fn batch_edit_channel_undo_preserves_forwarding_on_a_later_save() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("catalog.json");
        let connections = ["a", "b"].map(|id| {
            serde_json::json!({
                "id": id, "name": id, "host": "ssh.test", "port": 22, "username": "ops",
                "created_at":"2026-01-01T00:00:00Z", "auth":{"type":"agent"},
                "options":{"agent_forwarding":true, "x11_forwarding":{"enabled":true}}
            })
        });
        std::fs::write(
            &path,
            serde_json::json!({"connections":connections}).to_string(),
        )
        .unwrap();
        let store = ConnectionStore::load_read_only(&path).unwrap();
        let targets = vec![
            Target::Connection("a".into()),
            Target::Connection("b".into()),
        ];
        let i18n = I18n::default();
        let mut draft = open(&store, targets.clone(), &i18n).unwrap();
        let merge = |draft: &Form| {
            draft
                .batch_edit
                .as_ref()
                .unwrap()
                .merge(
                    &store,
                    &targets[1],
                    draft,
                    &draft.batch_changes(),
                    &mut Fields::new(),
                    &i18n,
                )
                .unwrap()
                .unwrap()
        };
        draft.notes = "keep".into();
        draft.toggle_ssh_channel_strategy();
        let dedicated = merge(&draft);
        assert!(
            dedicated
                .ssh_channel_strategy
                .requires_dedicated_consumers()
        );
        assert!(!dedicated.agent_forwarding && !dedicated.x11_forwarding.enabled);
        draft.undo_batch("ssh_channel_strategy");
        let restored = merge(&draft);
        assert_eq!(restored.notes, "keep");
        assert!(!restored.ssh_channel_strategy.requires_dedicated_consumers());
        assert!(restored.agent_forwarding && restored.x11_forwarding.enabled);

        draft.agent_forwarding = false;
        draft.toggle_ssh_channel_strategy();
        draft.undo_batch("ssh_channel_strategy");
        let edited = merge(&draft);
        assert!(!edited.agent_forwarding && edited.x11_forwarding.enabled);
    }

    #[test]
    fn batch_edit_remote_desktop_explicit_inherit_clears_only_selected_overrides() {
        use oxideterm_connections::RemoteDesktopProfile;
        use oxideterm_remote_desktop::{
            RemoteDesktopModifierPreset, RemoteDesktopProtocol, VideoDecodePreference,
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("catalog.json");
        let profiles = ["a", "b"].map(|id| {
            let mut row =
                RemoteDesktopProfile::new(id, RemoteDesktopProtocol::Rdp, "rdp.test", 3389);
            row.id = id.into();
            if id == "b" {
                row.session_options.video_decode = Some(VideoDecodePreference::Software);
                row.session_options.display.default_resolution =
                    Some(oxideterm_remote_desktop::REMOTE_DESKTOP_COMMON_RESOLUTIONS[2]);
                row.session_options.keyboard.modifier_preset =
                    Some(RemoteDesktopModifierPreset::Passthrough);
            }
            row
        });
        std::fs::write(
            &path,
            serde_json::json!({"connections":[], "remote_desktop_profiles":profiles}).to_string(),
        )
        .unwrap();
        let store = ConnectionStore::load_read_only(&path).unwrap();
        let targets = vec![
            Target::RemoteDesktop("a".into()),
            Target::RemoteDesktop("b".into()),
        ];
        let i18n = I18n::default();
        let mut draft = open(&store, targets.clone(), &i18n).unwrap();
        let merge = |draft: &Form| {
            draft
                .batch_edit
                .as_ref()
                .unwrap()
                .merge(
                    &store,
                    &targets[1],
                    draft,
                    &draft.batch_changes(),
                    &mut Fields::new(),
                    &i18n,
                )
                .unwrap()
                .unwrap()
        };
        assert!(draft.mixed(Form::VIDEO_DECODE) && draft.mixed(Form::MODIFIER_PRESET));
        draft.select_video_decode(None);
        let video = merge(&draft);
        assert_eq!(video.remote_desktop_session_options.video_decode, None);
        assert_eq!(
            video
                .remote_desktop_session_options
                .keyboard
                .modifier_preset,
            Some(RemoteDesktopModifierPreset::Passthrough)
        );
        draft.undo_batch(Form::VIDEO_DECODE);
        assert!(draft.mixed(Form::VIDEO_DECODE));
        draft.select_modifier_preset(None);
        let keys = merge(&draft);
        assert_eq!(
            keys.remote_desktop_session_options.keyboard.modifier_preset,
            None
        );
        assert_eq!(
            keys.remote_desktop_session_options.video_decode,
            Some(VideoDecodePreference::Software)
        );
        draft.undo_batch(Form::MODIFIER_PRESET);
        assert!(draft.batch_changes().is_empty() && draft.mixed(Form::MODIFIER_PRESET));
        assert!(draft.mixed(Form::DEFAULT_RESOLUTION));
        draft.select_default_resolution(None);
        let display = merge(&draft).remote_desktop_session_options.display;
        assert_eq!(display.default_resolution, None);
        draft.undo_batch(Form::DEFAULT_RESOLUTION);
        assert!(draft.batch_changes().is_empty() && draft.mixed(Form::DEFAULT_RESOLUTION));
    }

    #[test]
    fn batch_edit_ble_detects_retargeting_but_rebases_metadata_on_the_latest_device() {
        use crate::form_state::NewConnectionSubmitAction;
        use oxideterm_connections::BleProfile;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("catalog.json");
        let profiles = ["a", "b"].map(|id| {
            let mut row = BleProfile::new(id, "0000180d-0000-1000-8000-00805f9b34fb");
            row.id = id.into();
            row.device_name = Some(id.into());
            row
        });
        let load = |profiles: &[BleProfile]| {
            std::fs::write(
                &path,
                serde_json::json!({"connections":[], "ble_profiles":profiles}).to_string(),
            )
            .unwrap();
            ConnectionStore::load_read_only(&path).unwrap()
        };
        let original = load(&profiles);
        let targets = vec![Target::Ble("a".into()), Target::Ble("b".into())];
        let i18n = I18n::default();
        let mut draft = open(&original, targets.clone(), &i18n).unwrap();
        draft.group = "Lab".into();
        let merge = |draft: &Form, live: &ConnectionStore| {
            draft.batch_edit.as_ref().unwrap().merge(
                live,
                &targets[1],
                draft,
                &draft.batch_changes(),
                &mut Fields::new(),
                &i18n,
            )
        };
        for field in ["adapter", "address", "name", "platform", "service"] {
            let mut changed = profiles.clone();
            let row = &mut changed[1];
            match field {
                "adapter" => row.adapter_mac = Some("02:00:00:00:00:01".into()),
                "address" => row.device_mac = Some("02:00:00:00:00:02".into()),
                "name" => row.device_name = Some("new-device".into()),
                "platform" => {
                    row.platform_identifier = Some("978dc58e-42cf-4ed0-bc5a-da3aa608f40d".into())
                }
                _ => row.service_uuid = "0000180f-0000-1000-8000-00805f9b34fb".into(),
            }
            row.pre_connect_command = Some("echo ready".into());
            let live = load(&changed);
            let mut merged = merge(&draft, &live).unwrap().unwrap();
            let (_, request) = crate::submission::prepare_ble_form(
                &mut merged,
                &live,
                &i18n,
                NewConnectionSubmitAction::Save,
            )
            .unwrap();
            let request = request.unwrap();
            let latest = &changed[1];
            assert_eq!(request.group.as_deref(), Some("Lab"));
            assert_eq!(request.pre_connect_command.as_deref(), Some("echo ready"));
            assert_eq!(request.adapter_mac, latest.adapter_mac);
            assert_eq!(request.device_mac, latest.device_mac);
            assert_eq!(request.device_name, latest.device_name);
            assert_eq!(request.platform_identifier, latest.platform_identifier);
            assert_eq!(request.service_uuid, latest.service_uuid);

            draft.assign("ble.selection");
            assert_eq!(
                merge(&draft, &live).unwrap_err().to_string(),
                i18n.t("sessionManager.batch.conflict"),
                "{field}"
            );
            draft.undo_batch("ble.selection");
        }
        // A missing live selection is a validation error, not a concurrent edit.
        draft.assign("ble.selection");
        assert_eq!(
            merge(&draft, &original).unwrap_err().to_string(),
            i18n.t("modals.new_connection.ble_open_failed")
        );
    }

    #[test]
    fn batch_edit_selection_and_offline_ports_respect_target_identity() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = ConnectionStore::load(dir.path().join("catalog.json")).unwrap();
        let i18n = I18n::default();
        let mut sqlite = HashSet::from([Selection::Sqlite("a".into())]);
        assert_eq!(
            selection(&store, &sqlite),
            Some(vec![Target::Sqlite("a".into())])
        );
        sqlite.insert(Selection::Sqlite("b".into()));
        assert!(selection(&store, &sqlite).is_none());

        for (id, port) in [("a", 22), ("b", 2222), ("c", 22)] {
            store
                .upsert_telnet_profile(SaveTelnetProfileRequest {
                    id: Some(id.into()),
                    name: id.into(),
                    host: format!("{id}.test"),
                    port,
                    ..Default::default()
                })
                .unwrap();
        }
        let items = HashSet::from([
            Selection::Telnet("b".into()),
            Selection::Telnet("a".into()),
            Selection::Telnet("c".into()),
        ]);
        let targets = selection(&store, &items).unwrap();
        let mut draft = open(&store, targets.clone(), &i18n).unwrap();
        assert!(draft.mixed("host") && draft.mixed("port"));
        draft.port = "22".into();
        let changed = targets
            .iter()
            .filter_map(|t| {
                draft
                    .batch_edit
                    .as_ref()
                    .unwrap()
                    .merge(
                        &store,
                        t,
                        &draft,
                        &draft.batch_changes(),
                        &mut Fields::new(),
                        &i18n,
                    )
                    .unwrap()
            })
            .map(|f| (f.host.clone(), f.port.clone()))
            .collect::<Vec<_>>();
        assert_eq!(changed, vec![("b.test".to_owned(), "22".to_owned())]);
        draft.undo_batch("port");
        assert!(draft.batch_changes().is_empty() && draft.mixed("port"));
        let mut mixed = items;
        store
            .upsert_serial_profile(SaveSerialProfileRequest {
                id: Some("a".into()),
                name: "offline".into(),
                port_path: "/dev/tty-no-device".into(),
                ..Default::default()
            })
            .unwrap();
        mixed.insert(Selection::Serial("a".into()));
        assert!(selection(&store, &mixed).is_none());
        store
            .upsert_serial_profile(SaveSerialProfileRequest {
                id: Some("b".into()),
                name: "backup".into(),
                port_path: "/dev/tty-backup".into(),
                ..Default::default()
            })
            .unwrap();
        let serial = vec![Target::Serial("a".into()), Target::Serial("b".into())];
        let mut draft = open(&store, serial.clone(), &i18n).unwrap();
        let ports = vec![crate::form_model::SerialPortInfo {
            port_path: "/dev/tty-new".into(),
            display_name: "USB".into(),
            port_type: "USB".into(),
            manufacturer: None,
            product: None,
            serial_number: None,
            vid: None,
            pid: None,
        }];
        let mut single = Form::default();
        single.apply_serial_ports(ports.clone());
        assert_eq!(single.serial_port_path, "/dev/tty-new");
        draft.apply_serial_ports(ports);
        draft.serial_baud_rate = "57600".into();
        for (target, path) in serial.iter().zip(["/dev/tty-no-device", "/dev/tty-backup"]) {
            let row = draft
                .batch_edit
                .as_ref()
                .unwrap()
                .merge(
                    &store,
                    target,
                    &draft,
                    &draft.batch_changes(),
                    &mut Fields::new(),
                    &i18n,
                )
                .unwrap()
                .unwrap();
            assert_eq!(row.serial_port_path, path);
            assert_eq!(row.serial_baud_rate, "57600");
        }
        store
            .upsert_serial_profile(SaveSerialProfileRequest {
                id: Some("b".into()),
                name: "backup".into(),
                port_path: "/dev/tty-other-window".into(),
                ..Default::default()
            })
            .unwrap();
        draft.serial_port_path = "/dev/tty-new".into();
        let conflict = draft
            .batch_edit
            .as_ref()
            .unwrap()
            .merge(
                &store,
                &serial[1],
                &draft,
                &draft.batch_changes(),
                &mut Fields::new(),
                &i18n,
            )
            .unwrap_err();
        assert_eq!(
            conflict.to_string(),
            i18n.t("sessionManager.batch.conflict")
        );
    }
}
