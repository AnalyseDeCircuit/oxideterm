use super::super::*;
use crate::workspace::connection_monitor::{HostToolsNotice, LOCAL_HOST_CONNECTION_ID};

/// Pane identity herdr exports into every process of a managed pane.
const HERDR_PANE_ENV_VARS: [&str; 5] = [
    "HERDR_ENV",
    "HERDR_PANE_ID",
    "HERDR_TAB_ID",
    "HERDR_WORKSPACE_ID",
    "HERDR_SOCKET_PATH",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_tool_terminal_runs_native_command_without_loading_preferred_shell() {
        let line = if cfg!(windows) {
            "echo oxide-host-tool&exit 7"
        } else {
            "printf oxide-host-tool; exit 7"
        };
        let config = local_host_tool_terminal_config(line, "Host tool");
        let shell = config.shell.unwrap();
        let args = shell.args.clone();
        let mut process = std::process::Command::new(&shell.path);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            assert!(shell.path.ends_with(r"System32\cmd.exe"));
            // ConPTY passes the shell's command tail without CRT escaping.
            for arg in args {
                process.raw_arg(arg);
            }
        }
        #[cfg(unix)]
        {
            assert_eq!(shell.path, std::path::Path::new("/bin/sh"));
            process.args(args);
        }
        let output = process.output().unwrap();
        assert_eq!(
            String::from_utf8(output.stdout).unwrap().trim(),
            "oxide-host-tool"
        );
        assert_eq!(output.status.code(), Some(7));
    }
}

fn local_host_tool_terminal_config(command: &str, title: &str) -> LocalPtyConfig {
    // Match the native host used by captures, not the user's preferred WSL or custom shell.
    #[cfg(windows)]
    let shell = {
        let root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
        oxideterm_terminal::ShellInfo::new(
            "host-tool",
            title,
            std::path::PathBuf::from(root).join(r"System32\cmd.exe"),
        )
        .with_args(vec!["/D".into(), "/K".into(), command.into()])
    };
    #[cfg(not(windows))]
    let shell = oxideterm_terminal::ShellInfo::new("host-tool", title, "/bin/sh")
        .with_args(vec!["-c".into(), format!("{command}\nexec /bin/sh -i")]);
    LocalPtyConfig {
        shell: Some(shell),
        load_profile: false,
        remove_env: HERDR_PANE_ENV_VARS
            .iter()
            .map(|name| (*name).to_owned())
            .collect(),
        ..Default::default()
    }
}

impl WorkspaceApp {
    /// Handles the one-shot window work that must remain with workspace-owned nodes and tabs.
    pub(in crate::workspace) fn handle_host_tools_window_request(
        &mut self,
        request: &HostToolsWindowRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(intent) = request.take() else {
            return;
        };
        match intent {
            HostToolsWindowIntent::OpenLocalMultiplexer {
                command,
                title,
                opened_notice,
                missing_notice,
            } => {
                // The inventory belongs to the native host, even if the preferred terminal starts WSL.
                #[cfg(windows)]
                let shell = {
                    let root =
                        std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
                    oxideterm_terminal::ShellInfo::new(
                        "host-multiplexer",
                        &title,
                        std::path::PathBuf::from(root).join(r"System32\cmd.exe"),
                    )
                    .with_args(vec!["/D".into(), "/C".into(), command])
                };
                #[cfg(not(windows))]
                let shell =
                    oxideterm_terminal::ShellInfo::new("host-multiplexer", &title, "/bin/sh")
                        .with_args(vec!["-c".into(), command]);
                let config = LocalPtyConfig {
                    shell: Some(shell),
                    remove_env: HERDR_PANE_ENV_VARS
                        .iter()
                        .copied()
                        .chain([
                            "HERDR_SESSION",
                            "ZELLIJ",
                            "ZELLIJ_SESSION_NAME",
                            "ZELLIJ_PANE_ID",
                        ])
                        .map(str::to_owned)
                        .collect(),
                    ..Default::default()
                };
                let opened = self
                    .create_local_terminal_tab_with_config(config, title, window, cx)
                    .is_ok();
                // The copy is earned by the tab, not by the click: reporting
                // the open before the terminal exists would cover a failed
                // launch with a success notice the user cannot act on.
                self.push_host_tools_window_notice(
                    if opened {
                        opened_notice
                    } else {
                        missing_notice
                    },
                    if opened {
                        TerminalNoticeVariant::Success
                    } else {
                        TerminalNoticeVariant::Error
                    },
                    cx,
                );
            }
            HostToolsWindowIntent::OpenExistingNodeTerminal {
                connection_id,
                command,
                title,
                opened_notice,
                missing_notice,
            } => {
                if connection_id == LOCAL_HOST_CONNECTION_ID {
                    self.open_local_host_tool_terminal(
                        &command,
                        title,
                        opened_notice,
                        missing_notice,
                        window,
                        cx,
                    );
                    cx.notify();
                    return;
                }
                let Some(node_id) = self.host_tools_terminal_node(&connection_id, cx) else {
                    self.push_host_tools_window_notice(
                        missing_notice,
                        TerminalNoticeVariant::Error,
                        cx,
                    );
                    cx.notify();
                    return;
                };
                // NodeRouter retains the physical connection; this creates only a tab consumer.
                match self.queue_ssh_terminal_tab_for_existing_node(
                    node_id,
                    Some(command),
                    title,
                    false,
                    window,
                    cx,
                ) {
                    Ok(()) => self.push_host_tools_window_notice(
                        opened_notice,
                        TerminalNoticeVariant::Success,
                        cx,
                    ),
                    Err(_) => self.push_host_tools_window_notice(
                        missing_notice,
                        TerminalNoticeVariant::Error,
                        cx,
                    ),
                }
                cx.notify();
            }
            HostToolsWindowIntent::BeginPlainTextImeSelection { input, event } => {
                let Some(target) = workspace_ime_target_for_plain_host_tools_input(input) else {
                    // Secret-bearing dialog input never crosses this plain-text
                    // frame boundary.
                    return;
                };
                self.begin_host_tools_ime_selection(target, &event, window, cx);
            }
            HostToolsWindowIntent::BeginRedisPasswordSelection(event) => {
                self.begin_host_tools_ime_selection(
                    WorkspaceImeTarget::Host(
                        oxideterm_gpui_host_tools::HostToolsTextInput::RedisPassword,
                    ),
                    &event,
                    window,
                    cx,
                );
            }
            HostToolsWindowIntent::PrepareTmuxInputDialog => {
                // Only focus state crosses this boundary; the zeroizing input stays in the Entity.
                self.ime_marked_text = None;
                self.clear_ime_selection();
                self.show_active_input_caret(cx);
                window.focus(&self.focus_handle, cx);
                cx.notify();
            }
            HostToolsWindowIntent::PrepareTmuxConfirm => {
                self.reset_standard_confirm_focus();
                cx.notify();
            }
            HostToolsWindowIntent::PrepareMuxInputDialog => {
                // Only focus state crosses this boundary; the zeroizing input stays in the Entity.
                self.ime_marked_text = None;
                self.clear_ime_selection();
                self.show_active_input_caret(cx);
                window.focus(&self.focus_handle, cx);
                cx.notify();
            }
            HostToolsWindowIntent::PrepareMuxConfirm => {
                self.reset_standard_confirm_focus();
                cx.notify();
            }
            HostToolsWindowIntent::UpdatePreference {
                connection_id,
                config_id,
                tool,
                change,
            } => {
                if self
                    .update_host_tool_preference(
                        &connection_id,
                        config_id.as_deref(),
                        tool,
                        change,
                        cx,
                    )
                    .is_err()
                {
                    self.push_host_tools_window_notice(
                        self.i18n.t("sidebar.host_tools_polling.save_failed"),
                        TerminalNoticeVariant::Error,
                        cx,
                    );
                }
            }
            HostToolsWindowIntent::TogglePinHostTool(tool) => {
                let key = oxideterm_settings::HostToolId::from(tool).as_str();
                let pinned = &mut self
                    .settings_store
                    .settings_mut()
                    .sidebar_ui
                    .pinned_host_tools;
                if let Some(pos) = pinned.iter().position(|entry| entry == key) {
                    pinned.remove(pos);
                } else {
                    pinned.push(key.to_string());
                }
                self.persist_sidebar_settings_store(cx);
                cx.notify();
            }
        }
    }

    /// Diagnostic output stays in a native-host shell after the command finishes.
    fn open_local_host_tool_terminal(
        &mut self,
        command: &str,
        title: String,
        opened_notice: String,
        missing_notice: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let config = local_host_tool_terminal_config(command, &title);
        let opened = self
            .create_local_terminal_tab_with_config(config, title, window, cx)
            .is_ok();
        if opened {
            self.push_host_tools_window_notice(opened_notice, TerminalNoticeVariant::Success, cx);
        } else {
            self.push_host_tools_window_notice(missing_notice, TerminalNoticeVariant::Error, cx);
        }
    }

    pub(in crate::workspace) fn push_host_tools_window_notice(
        &self,
        title: String,
        variant: TerminalNoticeVariant,
        cx: &App,
    ) {
        self.push_workspace_notice(
            TerminalNotice {
                title,
                description: None,
                status_text: None,
                progress: None,
                variant,
            },
            cx,
        );
    }

    pub(in crate::workspace) fn push_host_tools_notice(&self, notice: HostToolsNotice, cx: &App) {
        use oxideterm_gpui_host_tools::notice::NoticeTone;
        let (message, tone) = notice.localized(&self.i18n);
        let variant = match tone {
            NoticeTone::Warning => TerminalNoticeVariant::Warning,
            NoticeTone::Success => TerminalNoticeVariant::Success,
            NoticeTone::Error => TerminalNoticeVariant::Error,
        };
        self.push_workspace_notice(
            TerminalNotice {
                title: message,
                description: None,
                status_text: None,
                progress: None,
                variant,
            },
            cx,
        );
    }
}
