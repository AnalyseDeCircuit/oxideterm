use super::*;
use std::sync::Arc;

#[derive(Clone, PartialEq)]
pub(super) enum Edit {
    Command(QuickCommandEditorDraft),
    Category(QuickCommandCategoryDraft),
    Delete(String),
    DeleteCategory(String),
    Move(String, isize),
    MoveCategory(String, String),
    Import(PathBuf),
    Export(PathBuf),
}

struct Outcome {
    saved: Option<QuickCommandsSnapshot>,
    error: Option<String>,
    active: String,
    imported: Option<usize>,
}

impl Edit {
    fn write(&self, path: PathBuf, base: Arc<QuickCommandsSnapshot>, active: String) -> Outcome {
        // No shared trigger versions, editor state or target context cross into the worker.
        let mut store = QuickCommandsState::isolated(&path, base.clone(), active);
        let mut imported = None;
        match self {
            Self::Command(draft) => {
                store.upsert_editor_command(draft.clone());
            }
            Self::Category(draft) => {
                store.upsert_category(draft.clone());
            }
            Self::Delete(id) => {
                store.delete_command(id);
            }
            Self::DeleteCategory(id) => {
                store.delete_category(id);
            }
            Self::Move(id, delta) => {
                store.move_command(id, *delta);
            }
            Self::MoveCategory(id, target) => {
                store.move_category(id, target);
            }
            Self::Import(path) => {
                use std::io::Read;
                let limit = oxideterm_quick_commands::MAX_QUICK_COMMANDS_FILE_BYTES;
                let mut json = Zeroizing::new(String::new());
                if let Ok(file) = fs::File::open(path)
                    && file
                        .metadata()
                        .is_ok_and(|meta| meta.is_file() && meta.len() <= limit)
                    && file.take(limit + 1).read_to_string(&mut json).is_ok()
                    && json.len() as u64 <= limit
                {
                    let result =
                        store.apply_snapshot_json(&json, QuickCommandImportStrategy::Rename);
                    if result.errors.is_empty() {
                        imported = Some(result.imported as usize);
                    }
                }
            }
            Self::Export(path) => {
                store.last_persist_error = store
                    .export_snapshot_json()
                    .map(Zeroizing::new)
                    .and_then(|json| {
                        oxideterm_atomic_file::durable_write(path, json.as_bytes())
                            .map_err(|e| e.to_string())
                    })
                    .err();
            }
        }
        Outcome {
            saved: (!Arc::ptr_eq(&base, &store.data)).then(|| Arc::unwrap_or_clone(store.data)),
            error: store.last_persist_error,
            active: store.active_category,
            imported,
        }
    }
}

impl QuickCommandsView {
    pub(super) fn enqueue(&mut self, edit: Edit, cx: &mut Context<Self>) {
        if !self.manager
            && let Some(manager) = self
                .state
                .read(cx)
                .views
                .as_ref()
                .map(|v| v.manager.clone())
        {
            manager.update(cx, |view, cx| view.enqueue(edit, cx));
            return;
        }
        if matches!(edit, Edit::Command(_) | Edit::Category(_)) && self.edits.contains(&edit) {
            return;
        }
        self.edits.push_back(edit);
        if self.saving.is_none() {
            self.next_edit(cx);
        }
    }

    fn next_edit(&mut self, cx: &mut Context<Self>) {
        let Some(edit) = self.edits.front().cloned() else {
            return;
        };
        let store = &self.state.read(cx).store;
        let (path, base, active) = (
            store.settings_path.clone(),
            store.data.clone(),
            store.active_category.clone(),
        );
        let expected = base.clone();
        self.saving = Some(cx.spawn(async move |weak, cx| {
            let job = async move { edit.write(path, base, active) };
            #[cfg(not(target_family = "wasm"))]
            let outcome = cx.background_executor().spawn(job).await;
            #[cfg(target_family = "wasm")]
            let outcome = job.await;
            let _ = weak.update(cx, |this, cx| {
                this.saving = None;
                let Some(edit) = this.edits.pop_front() else {
                    return;
                };
                this.finish_edit(edit, expected, outcome, cx);
                this.next_edit(cx);
            });
        }));
    }

    fn finish_edit(
        &mut self,
        edit: Edit,
        expected: Arc<QuickCommandsSnapshot>,
        outcome: Outcome,
        cx: &mut Context<Self>,
    ) {
        if let Edit::Export(path) = &edit {
            let ok = outcome.error.is_none();
            self.push_workspace_notice(
                QuickCommandsNotice {
                    title: self.i18n.t(if ok {
                        "terminal.quick_commands.export_success"
                    } else {
                        "terminal.quick_commands.export_failed"
                    }),
                    description: ok.then(|| path.to_string_lossy().into_owned()),
                    variant: if ok {
                        QuickCommandsNoticeKind::Success
                    } else {
                        QuickCommandsNoticeKind::Error
                    },
                },
                cx,
            );
            return;
        }
        let applied = self.state.update(cx, |terminal, cx| {
            let store = &mut terminal.store;
            // A sync reload or an external command edit supersedes this completion.
            if !Arc::ptr_eq(&store.data, &expected) {
                return false;
            }
            let Some(saved) = outcome.saved else {
                if let Some(error) = outcome.error {
                    store.last_persist_error = Some(error);
                }
                return false;
            };
            store.publish(saved);
            match &edit {
                Edit::Command(draft) if store.command_editor.as_ref() == Some(draft) => {
                    store.command_editor = None;
                    terminal.command_input = None;
                    terminal.command_input_subscription = None;
                    store.focused_input = None;
                    store.highlighted_command = None;
                }
                Edit::Category(draft) if store.category_editor.as_ref() == Some(draft) => {
                    store.category_editor = None;
                    store.active_category = outcome.active;
                    store.focused_input = None;
                    store.highlighted_command = None;
                }
                Edit::Delete(_) | Edit::DeleteCategory(_) => store.highlighted_command = None,
                Edit::Move(..) => {
                    if let Some(editor) = &mut store.command_editor
                        && let Some(command) = store
                            .data
                            .commands
                            .iter()
                            .find(|c| Some(&c.id) == editor.id.as_ref())
                    {
                        editor.sort_order = command.sort_order;
                    }
                }
                _ => {}
            }
            if let Some(views) = &terminal.views {
                cx.notify(views.dock.entity_id());
            }
            true
        });
        if applied {
            if matches!(edit, Edit::DeleteCategory(_)) {
                self.dispatch(QuickCommandsRequest::CheckQuickBarCategory, None, cx);
            }
            self.dispatch(QuickCommandsRequest::StoreChanged, None, cx);
        }
        if matches!(edit, Edit::Import(_)) {
            let notice = if let Some(count) = outcome.imported {
                QuickCommandsNotice {
                    title: self
                        .i18n
                        .t_count("terminal.quick_commands.import_success", count as u64),
                    description: None,
                    variant: QuickCommandsNoticeKind::Success,
                }
            } else {
                QuickCommandsNotice {
                    title: self.i18n.t("terminal.quick_commands.import_failed"),
                    description: None,
                    variant: QuickCommandsNoticeKind::Error,
                }
            };
            self.push_workspace_notice(notice, cx);
        }
        cx.notify();
    }
}
