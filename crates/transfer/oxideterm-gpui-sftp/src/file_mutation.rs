// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use oxideterm_i18n::I18n;
#[cfg(not(target_family = "wasm"))]
use oxideterm_sftp::MutationSession;

use super::*;

pub enum SftpDialogSubmission {
    Close,
    Wait,
    ResolveConflict,
    UpdateBookmark {
        id: String,
        name: String,
        local_path: String,
        remote_path: String,
        sync_browsing: bool,
    },
    LocalNotice(TerminalNotice),
    Remote(SftpRemoteMutation),
    Elevate {
        pane: SftpPane,
        remote_id: SftpRemoteId,
        config: oxideterm_sftp::SftpElevationConfig,
        password: Option<zeroize::Zeroizing<String>>,
        saved_credential: Option<(String, String)>,
    },
}

pub struct SftpRemoteMutation {
    pub pane: SftpPane,
    pub clear_selection: bool,
    changes: Vec<SftpDirectoryChange>,
    operation: SftpFileOperation,
    notice: MutationNotice,
}

pub enum SftpFileOperation {
    Rename {
        from: String,
        to: String,
    },
    NewFolder(String),
    Delete(Vec<String>),
    Chmod {
        targets: Vec<oxideterm_sftp::ChmodTarget>,
        draft: oxideterm_sftp::PermissionModeDraft,
    },
}

enum MutationDetail {
    Text(String),
    RecursiveDeleted(I18n),
}

struct MutationNotice {
    title: String,
    detail: MutationDetail,
    error: String,
}

impl MutationNotice {
    fn success_detail(self_detail: MutationDetail, count: Option<u64>) -> Option<String> {
        match self_detail {
            MutationDetail::Text(text) => Some(text),
            MutationDetail::RecursiveDeleted(i18n) => {
                count.map(|count| i18n.t_count("sftp.toast.deleted_count", count))
            }
        }
    }
}

impl SftpRemoteMutation {
    pub fn operation(&self) -> &SftpFileOperation {
        &self.operation
    }

    #[cfg(not(target_family = "wasm"))]
    pub async fn execute(self, session: Result<MutationSession, String>) -> SftpWorkerResult {
        let result: Result<u64, String> = async {
            let session = session?;
            match self.operation() {
                SftpFileOperation::Rename { from, to } => {
                    session.rename(from, to).await?;
                    Ok(0)
                }
                SftpFileOperation::NewFolder(path) => {
                    session.mkdir(path).await?;
                    Ok(0)
                }
                SftpFileOperation::Delete(paths) => {
                    let mut count = 0_u64;
                    for path in paths {
                        count = count.saturating_add(session.delete_recursive(path).await?);
                    }
                    Ok(count)
                }
                SftpFileOperation::Chmod { targets, draft } => {
                    let count = session.chmod_batch(targets, *draft).await?;
                    Ok(count as u64)
                }
            }
        }
        .await;
        self.complete(result)
    }

    /// The host reports the recursive deletion count for the existing completion notice.
    pub fn complete(self, result: Result<u64, String>) -> SftpWorkerResult {
        self.complete_with_count(result.map(Some))
    }

    pub fn complete_with_count(self, result: Result<Option<u64>, String>) -> SftpWorkerResult {
        let description = MutationNotice::success_detail(
            self.notice.detail,
            result.as_ref().ok().copied().flatten(),
        );
        SftpWorkerResult::RemoteMutationComplete {
            result: result.map(|_| ()),
            changes: self.changes,
            toast: Some(SftpMutationToast {
                success_title: self.notice.title,
                success_description: description,
                error_title: self.notice.error,
            }),
        }
    }
}

impl SftpWorkspaceEntity {
    pub fn submit_dialog(&mut self, i18n: &I18n, cx: &mut Context<Self>) -> SftpDialogSubmission {
        use SftpDialogSubmission::*;

        let Some(dialog) = self.dialog.clone() else {
            return Wait;
        };
        match &dialog {
            SftpDialog::Rename { pane, .. }
            | SftpDialog::NewFolder { pane, .. }
            | SftpDialog::Delete { pane, .. }
            | SftpDialog::Permissions { pane, .. }
                if self.pane_loading(*pane) =>
            {
                return Wait;
            }
            SftpDialog::Conflict if self.transfer_blocked() => return Wait,
            _ => {}
        }
        // Handle sudo elevation before touching `dialog_value` as a plain String so
        // typed passwords move directly into a zeroizing buffer without extra copies.
        if let SftpDialog::Elevate {
            pane,
            remote_id,
            saved_credentials,
            selected_credential,
            submitting,
            ..
        } = dialog
        {
            if submitting {
                return Wait;
            }
            let target_user = self.dialog_elevate_user.trim().to_owned();
            let target_user = if target_user.is_empty() {
                oxideterm_sftp::DEFAULT_SUDO_USER.to_owned()
            } else {
                target_user
            };
            if let Err(err) = oxideterm_sftp::validate_sudo_user(&target_user) {
                if let Some(SftpDialog::Elevate { error, .. }) = self.dialog.as_mut() {
                    *error = Some(err);
                }
                cx.notify();
                return Wait;
            }
            let custom_server_path = self.dialog_elevate_server_path.trim().to_owned();
            let custom_server_path = (!custom_server_path.is_empty()).then_some(custom_server_path);
            if let Some(path) = custom_server_path.as_deref()
                && let Err(err) = oxideterm_sftp::validate_sftp_server_path(path)
            {
                if let Some(SftpDialog::Elevate { error, .. }) = self.dialog.as_mut() {
                    *error = Some(err);
                }
                cx.notify();
                return Wait;
            }
            let saved = selected_credential
                .and_then(|idx| saved_credentials.get(idx))
                .map(|choice| (choice.scope_id.clone(), choice.credential_id.clone()));
            let mut raw_password = std::mem::replace(
                &mut self.dialog_elevate_password,
                zeroize::Zeroizing::new(String::new()),
            );
            let password = if saved.is_some() || raw_password.is_empty() {
                zeroize::Zeroize::zeroize(&mut *raw_password);
                None
            } else {
                Some(raw_password)
            };
            if let Some(SftpDialog::Elevate {
                submitting, error, ..
            }) = self.dialog.as_mut()
            {
                *submitting = true;
                *error = None;
            }
            self.set_input_focus(None, cx);
            cx.notify();
            return Elevate {
                pane,
                remote_id,
                config: oxideterm_sftp::SftpElevationConfig {
                    target_user,
                    custom_server_path,
                },
                password,
                saved_credential: saved,
            };
        }
        let name = self.input_value(SftpInput::DialogValue).trim().to_owned();
        let (pane, operation, notice, clear_selection) = match dialog {
            SftpDialog::Rename {
                pane,
                old_name,
                old_path,
            } => {
                if name.is_empty() {
                    return Close;
                }
                let dir = self.mutation_directory(pane);
                let from = if dir.remote {
                    old_path
                        .filter(|_| pane == SftpPane::Remote)
                        .or_else(|| {
                            dir.files
                                .iter()
                                .find(|file| file.name == old_name)
                                .map(|file| file.path.clone())
                        })
                        .unwrap_or_else(|| join_sftp_path(dir.path, &old_name))
                } else {
                    join_local_path(dir.path, &old_name)
                };
                let to = if dir.remote {
                    join_sftp_path(&parent_path(&from, true), &name)
                } else {
                    join_local_path(dir.path, &name)
                };
                let notice = MutationNotice {
                    title: i18n.t("sftp.toast.renamed"),
                    detail: MutationDetail::Text(
                        i18n.t("sftp.toast.renamed_detail")
                            .replace("{{old}}", &old_name)
                            .replace("{{new}}", &name),
                    ),
                    error: i18n.t("sftp.toast.rename_failed"),
                };
                (pane, SftpFileOperation::Rename { from, to }, notice, false)
            }
            SftpDialog::NewFolder { pane, remote_path } => {
                if name.is_empty() {
                    return Close;
                }
                let dir = self.mutation_directory(pane);
                let path = if dir.remote {
                    let base = remote_path
                        .as_deref()
                        .filter(|_| pane == SftpPane::Remote)
                        .unwrap_or(dir.path);
                    join_sftp_path(base, &name)
                } else {
                    join_local_path(dir.path, &name)
                };
                let notice = MutationNotice {
                    title: i18n.t("sftp.toast.folder_created"),
                    detail: MutationDetail::Text(name),
                    error: i18n.t("sftp.toast.create_folder_failed"),
                };
                (pane, SftpFileOperation::NewFolder(path), notice, false)
            }
            SftpDialog::Delete { pane, files, paths } => {
                let dir = self.mutation_directory(pane);
                let targets: Vec<_> = match (pane, dir.remote) {
                    (SftpPane::Local, false) => files
                        .iter()
                        .map(|file| join_local_path(dir.path, file))
                        .collect(),
                    (SftpPane::Remote, true) if !paths.is_empty() => paths,
                    _ => self
                        .named_files(pane, files.iter())
                        .map(|(_, file)| file.path.clone())
                        .collect(),
                };
                let detail = if pane == SftpPane::Remote {
                    MutationDetail::RecursiveDeleted(i18n.clone())
                } else {
                    MutationDetail::Text(
                        i18n.t_count("sftp.toast.deleted_count", targets.len() as u64),
                    )
                };
                let notice = MutationNotice {
                    title: i18n.t("sftp.toast.deleted"),
                    detail,
                    error: i18n.t("sftp.toast.delete_failed"),
                };
                let clear = pane == SftpPane::Remote || !dir.remote;
                (pane, SftpFileOperation::Delete(targets), notice, clear)
            }
            SftpDialog::Permissions {
                pane,
                targets,
                display_path,
                draft,
                ..
            } => {
                if !self.can_submit_permissions() {
                    return Wait;
                }
                let detail = if targets.len() == 1 {
                    let target_label = display_path
                        .rsplit('/')
                        .find(|segment| !segment.is_empty())
                        .unwrap_or(&display_path);
                    let text = match draft.format_exact_octal() {
                        Some(mode) => format!("{target_label} ({mode})"),
                        None => target_label.to_owned(),
                    };
                    MutationDetail::Text(text)
                } else {
                    MutationDetail::Text(
                        i18n.t_count("sftp.toast.permissions_updated_count", targets.len() as u64),
                    )
                };
                let notice = MutationNotice {
                    title: i18n.t("sftp.toast.permissions_updated"),
                    detail,
                    error: i18n.t("sftp.toast.permissions_failed"),
                };
                (
                    pane,
                    SftpFileOperation::Chmod {
                        targets: Arc::unwrap_or_clone(targets),
                        draft,
                    },
                    notice,
                    false,
                )
            }
            SftpDialog::BookmarkEdit { bookmark_id, .. } => {
                let local_path = self
                    .input_value(SftpInput::BookmarkLocalPath)
                    .trim()
                    .to_owned();
                let remote_path = self
                    .input_value(SftpInput::BookmarkRemotePath)
                    .trim()
                    .to_owned();
                return if name.is_empty() || local_path.is_empty() || remote_path.is_empty() {
                    Wait
                } else {
                    UpdateBookmark {
                        id: bookmark_id,
                        name,
                        local_path,
                        remote_path,
                        sync_browsing: self.dialog_bookmark_sync_browsing,
                    }
                };
            }
            SftpDialog::Conflict => return ResolveConflict,
            _ => return Close,
        };

        let dir = self.mutation_directory(pane);
        if dir.remote {
            let mut parents = HashSet::new();
            let mut add = |path: &str| {
                parents.insert(parent_path(path, true));
            };
            match &operation {
                SftpFileOperation::Rename { from, to } => {
                    add(from);
                    add(to);
                }
                SftpFileOperation::NewFolder(path) => add(path),
                SftpFileOperation::Delete(paths) => {
                    for path in paths {
                        add(path);
                    }
                }
                SftpFileOperation::Chmod { targets, .. } => {
                    for target in targets {
                        add(&target.path);
                    }
                }
            }
            let endpoint = match pane {
                SftpPane::Local => &self.pair_primary_remote_id,
                SftpPane::Remote => &self.current_remote_id,
            };
            let changes = parents
                .into_iter()
                .map(|path| SftpDirectoryChange {
                    remote: endpoint.clone(),
                    path,
                    #[cfg(not(target_family = "wasm"))]
                    elevation: self.pane_elevated_handle(pane).as_ref().map(Arc::downgrade),
                })
                .collect();
            return Remote(SftpRemoteMutation {
                changes,
                pane,
                clear_selection,
                operation,
                notice,
            });
        }
        if self.local_mutation_task.is_some() {
            return Wait;
        }
        let path = dir.path.to_owned();
        let work = self.local_host.mutate(&path, operation, cx);
        if clear_selection && self.clear_selection(pane) {
            cx.notify();
        }
        match work {
            oxideterm_gpui_file_manager::filesystem::FileIo::Ready(result) => {
                if result.is_ok() {
                    self.reload_local_directory(None, cx);
                }
                LocalNotice(Self::local_notice(notice, result))
            }
            pending => {
                self.local_mutation_task = pending.deliver(self, cx, move |state, result, cx| {
                    state.local_mutation_task = None;
                    // A recursive delete may have changed the directory before failing.
                    if state.local_path == path && state.pair_primary_remote_id.is_none() {
                        state.reload_local_directory(None, cx);
                    }
                    let toast = Self::local_notice(notice, result);
                    cx.emit(SftpWorkspaceEvent::WorkerEffectsReady(
                        SftpWorkspaceEffects {
                            delivery: state.worker_tx.clone(),
                            effects: RefCell::new(VecDeque::from([SftpWorkspaceEffect::Toast {
                                title: toast.title,
                                description: toast.description,
                                variant: toast.variant,
                            }])),
                        },
                    ));
                    cx.notify();
                });
                Close
            }
        }
    }

    fn local_notice(notice: MutationNotice, result: std::io::Result<()>) -> TerminalNotice {
        let (title, description, variant) = match result {
            Ok(()) => (
                notice.title,
                MutationNotice::success_detail(notice.detail, None),
                TerminalNoticeVariant::Success,
            ),
            Err(error) => (
                notice.error,
                Some(error.to_string()),
                TerminalNoticeVariant::Error,
            ),
        };
        TerminalNotice {
            title,
            description,
            status_text: None,
            progress: None,
            variant,
        }
    }

    fn mutation_directory(&self, pane: SftpPane) -> MutationDirectory<'_> {
        match pane {
            SftpPane::Local => MutationDirectory {
                path: &self.local_path,
                files: &self.local_files,
                remote: self.pair_primary_remote_id.is_some(),
            },
            SftpPane::Remote => MutationDirectory {
                path: &self.remote_path,
                files: &self.remote_files,
                remote: true,
            },
        }
    }
}

struct MutationDirectory<'a> {
    path: &'a str,
    files: &'a [SftpFileEntry],
    remote: bool,
}

#[cfg(not(target_family = "wasm"))]
impl SftpFileOperation {
    pub(crate) fn apply_local(
        self,
        local_path: &str,
        context: Option<oxideterm_audit::AuditContext>,
    ) -> std::io::Result<()> {
        match self {
            Self::Rename { from, to } => {
                let audit = oxideterm_audit::AuditOperation::in_context(
                    context.as_ref(),
                    oxideterm_audit::AuditCategory::File,
                    "file_rename",
                    Some(&format!("{from} → {to}")),
                );
                let result = std::fs::rename(&from, &to);
                audit.result(&result);
                result
            }
            Self::NewFolder(path) => {
                let audit = oxideterm_audit::AuditOperation::in_context(
                    context.as_ref(),
                    oxideterm_audit::AuditCategory::File,
                    "file_mkdir",
                    Some(&path),
                );
                let result = std::fs::create_dir_all(&path);
                audit.result(&result);
                result
            }
            Self::Delete(files) => delete_local_files(local_path, files, context),
            Self::Chmod { .. } => Err(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "Changing permissions is only supported on SFTP connections.",
            )),
        }
    }
}

#[cfg(not(target_family = "wasm"))]
fn delete_local_files(
    local_path: &str,
    files: Vec<String>,
    context: Option<oxideterm_audit::AuditContext>,
) -> std::io::Result<()> {
    let count = files.len();
    let mut audit = oxideterm_audit::AuditOperation::in_context(
        context.as_ref(),
        oxideterm_audit::AuditCategory::File,
        "file_delete_recursive",
        Some(&format!("path={local_path}; requested={count}")),
    );
    let child_context = context.map(|mut context| {
        context.parent_id = audit.id().map(str::to_owned);
        context
    });
    let mut result = Ok(());
    let mut removed = 0usize;
    let mut failed_path = None;
    for path in files {
        let is_directory = std::fs::metadata(&path).is_ok_and(|metadata| metadata.is_dir());
        let child = oxideterm_audit::AuditOperation::in_context(
            child_context.as_ref(),
            oxideterm_audit::AuditCategory::File,
            if is_directory {
                "file_delete_recursive"
            } else {
                "file_delete"
            },
            Some(&path),
        );
        result = if is_directory {
            std::fs::remove_dir_all(&path)
        } else {
            std::fs::remove_file(&path)
        };
        child.result(&result);
        if result.is_err() {
            failed_path = Some(path);
            break;
        }
        removed += 1;
    }
    audit.summary(&format!("path={local_path}; requested={count}; removed={removed}; unprocessed={}; failed_path={}; nested_items=unavailable:remove_dir_all", count.saturating_sub(removed + usize::from(result.is_err())), failed_path.as_deref().unwrap_or("none")));
    audit.finish(
        if result.is_ok() {
            oxideterm_audit::AuditOutcome::Succeeded
        } else if removed > 0 {
            oxideterm_audit::AuditOutcome::Partial
        } else {
            oxideterm_audit::AuditOutcome::Failed
        },
        oxideterm_audit::AuditEvidence::Protocol,
        None,
        None,
    );

    result
}
