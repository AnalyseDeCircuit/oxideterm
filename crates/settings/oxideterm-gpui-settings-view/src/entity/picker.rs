use gpui::{App, Context, PathPromptOptions};
use oxideterm_connections::{
    ConnectionImportSource, DEFAULT_SSH_CONFIG_EXPORT_FILENAME, SavedConnection,
    write_connections_to_ssh_config_file,
};
use oxideterm_i18n::I18n;
use oxideterm_settings::PersistedSettings;
use oxideterm_settings_model::ThemeTarget;
use std::{
    future::Future,
    path::{Path, PathBuf},
};

use super::SettingsWorkspaceEntity;

pub fn pick_paths(
    cx: &App,
    prompt: String,
    directories: bool,
    multiple: bool,
) -> impl Future<Output = Option<Vec<PathBuf>>> + use<> {
    let receiver = cx.prompt_for_paths(PathPromptOptions {
        files: !directories,
        directories,
        multiple,
        prompt: Some(prompt.into()),
    });
    async move { receiver.await.ok()?.ok()? }
}

pub fn pick_path(
    cx: &App,
    prompt: String,
    directories: bool,
) -> impl Future<Output = Option<PathBuf>> + use<> {
    let selection = pick_paths(cx, prompt, directories, false);
    async move { selection.await?.into_iter().next() }
}

pub fn pick_save_path(
    cx: &App,
    directory: PathBuf,
    suggested_name: &str,
) -> impl Future<Output = Result<Option<PathBuf>, String>> + use<> {
    let receiver = cx.prompt_for_new_path(&directory, Some(suggested_name));
    async move {
        match receiver.await {
            Ok(Ok(path)) => Ok(path),
            Ok(Err(error)) => Err(error.to_string()),
            Err(error) => Err(error.to_string()),
        }
    }
}

fn default_ssh_config_export_directory() -> PathBuf {
    // Prefer a user-visible directory so users pick a standalone file rather than
    // colliding with ~/.ssh/config; the backend still blocks ~/.ssh/config explicitly.
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from);
    if let Some(home) = home {
        let downloads = home.join("Downloads");
        if downloads.is_dir() {
            return downloads;
        }
        return home;
    }
    PathBuf::from(".")
}

fn format_ssh_config_export_status(
    i18n: &I18n,
    path: &Path,
    summary: &oxideterm_connections::SshConfigExportSummary,
) -> String {
    let mut parts = vec![i18n.t_count_with(
        "settings_view.connections.ssh_config.export_success",
        summary.exported_hosts as u64,
        &[("path", &path.display().to_string())],
    )];
    if summary.managed_key_hosts > 0 {
        parts.push(i18n.t_count(
            "settings_view.connections.ssh_config.export_managed_keys_note",
            summary.managed_key_hosts as u64,
        ));
    }
    if summary.omitted_proxy_commands > 0 {
        parts.push(i18n.t_count(
            "settings_view.connections.ssh_config.export_proxy_commands_note",
            summary.omitted_proxy_commands as u64,
        ));
    }
    parts.join(" · ")
}

impl SettingsWorkspaceEntity {
    pub fn pick_data_directory(&mut self, i18n: &I18n, cx: &mut Context<Self>) {
        let selection = pick_path(
            cx,
            i18n.t("settings_view.general.select_data_directory"),
            true,
        );
        self.start_data_directory_picker(selection, cx);
    }

    pub fn pick_managed_key_file(&mut self, i18n: &I18n, cx: &mut Context<Self>) {
        let selection = pick_path(
            cx,
            i18n.t("modals.managed_key.import_file.browse_title"),
            false,
        );
        self.start_managed_key_file_picker(
            async move {
                let path = selection.await?;
                let name = path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("Managed SSH Key");
                Some((path.display().to_string(), name.to_owned()))
            },
            cx,
        );
    }

    pub fn pick_connection_import(
        &mut self,
        i18n: &I18n,
        directories: bool,
        cx: &mut Context<Self>,
    ) {
        let multiple =
            !directories && self.connection_import_source() != ConnectionImportSource::Termius;
        let prompt = i18n.t(if directories {
            "settings_view.connections.importers.choose_directory"
        } else {
            "settings_view.connections.importers.choose_files"
        });
        let selection = pick_paths(cx, prompt, directories, multiple);
        self.start_connection_import_path_picker(
            async move {
                let paths = selection.await?;
                (!paths.is_empty()).then(|| {
                    paths
                        .into_iter()
                        .map(|path| path.display().to_string())
                        .collect()
                })
            },
            cx,
        );
    }

    pub fn pick_ai_import_docs(&mut self, i18n: &I18n, cx: &mut Context<Self>) {
        let prompt = i18n.t("settings_view.connections.importers.ai_choose_doc_files");
        let selection = pick_paths(cx, prompt, false, true);
        self.start_ai_import_doc_picker(
            async move {
                let paths = selection.await?;
                (!paths.is_empty()).then(|| {
                    paths
                        .into_iter()
                        .map(|path| path.display().to_string())
                        .collect()
                })
            },
            cx,
        );
    }

    pub fn export_ssh_config(
        &mut self,
        connections: Vec<SavedConnection>,
        logins: Vec<oxideterm_connections::SshLoginCredential>,
        i18n: &I18n,
        cx: &mut Context<Self>,
    ) {
        let selection = pick_save_path(
            cx,
            default_ssh_config_export_directory(),
            DEFAULT_SSH_CONFIG_EXPORT_FILENAME,
        );
        let i18n = i18n.clone();
        self.ssh_config_export_task = Some(cx.spawn(async move |settings, cx| {
            let status = match selection.await {
                Ok(None) => None,
                Err(error) => Some(i18n.t_with(
                    "settings_view.connections.ssh_config.export_failed",
                    &[("error", &error)],
                )),
                Ok(Some(path)) => {
                    let write_path = path.clone();
                    let result = cx
                        .background_executor()
                        .spawn(async move {
                            write_connections_to_ssh_config_file(&write_path, &connections, &logins)
                        })
                        .await;
                    Some(match result {
                        Ok(summary) => format_ssh_config_export_status(&i18n, &path, &summary),
                        Err(error) => i18n.t_with(
                            "settings_view.connections.ssh_config.export_failed",
                            &[("error", &error.to_string())],
                        ),
                    })
                }
            };
            let _ = settings.update(cx, |settings, cx| {
                settings.ssh_config_export_task = None;
                if let Some(status) = status {
                    settings.ssh_config_export_status = Some(status);
                }
                cx.notify();
            });
        }));
    }

    pub fn pick_theme_import(
        &mut self,
        target: ThemeTarget,
        i18n: &I18n,
        runtime: tokio::runtime::Handle,
        cx: &mut Context<Self>,
    ) {
        let selection = pick_path(cx, i18n.t("settings_view.appearance.theme_import"), false);
        self.start_theme_import(target, self.editing_scheme(), selection, runtime, cx);
    }

    pub fn pick_theme_export(
        &mut self,
        target: ThemeTarget,
        settings: &PersistedSettings,
        system_dark: bool,
        runtime: tokio::runtime::Handle,
        cx: &mut Context<Self>,
    ) {
        let dark = self.appearance_edit_dark.unwrap_or(system_dark);
        let theme_id = target.scheme_id(settings, dark);
        match oxideterm_settings_model::export_theme(settings, theme_id) {
            Ok((suggested_filename, json)) => {
                let selection = pick_save_path(
                    cx,
                    default_ssh_config_export_directory(),
                    &suggested_filename,
                );
                self.start_theme_export(Ok(json), selection, runtime, cx);
            }
            Err(error) => {
                self.start_theme_export(Err(error), async { Ok(None) }, runtime, cx);
            }
        }
    }

    pub fn editing_scheme(&self) -> Option<bool> {
        Some(self.appearance_edit_dark.unwrap_or(false))
    }

    pub fn edit_background_gallery(
        &mut self,
        operation: crate::background_page::BackgroundGalleryEdit,
        settings: &PersistedSettings,
        settings_path: &Path,
        runtime: tokio::runtime::Handle,
        is_bundled: fn(&Path, &Path) -> bool,
        i18n: &I18n,
        cx: &mut Context<Self>,
    ) {
        use crate::background_page::BackgroundGalleryEdit::*;
        let path = settings_path.to_owned();
        let style = self.background_settings_for_controls(settings);
        let current = style.image;
        let scheme = self.editing_scheme();
        match operation {
            Pick => {
                let selection = pick_paths(
                    cx,
                    i18n.t("settings_view.terminal.bg_select_title"),
                    false,
                    true,
                );
                self.start_background_image_import(
                    selection,
                    path,
                    super::BackgroundImportSelection {
                        image: current,
                        enabled: style.enabled,
                    },
                    scheme,
                    runtime,
                    cx,
                );
            }
            Remove(image) => {
                self.remove_background_image(path, image, current, scheme, runtime, is_bundled, cx);
            }
            Clear => {
                self.clear_background_image_gallery(path, current, scheme, runtime, is_bundled, cx);
            }
        }
    }
}
