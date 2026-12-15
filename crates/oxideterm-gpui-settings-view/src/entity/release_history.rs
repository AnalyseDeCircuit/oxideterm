use std::{collections::HashSet, sync::Arc, time::Duration};

use gpui::{Context, Task};
use oxideterm_gpui_ui::motion::{ExitPhase, ExitPresence};
use oxideterm_settings::{UpdateProxySettings, UpdateSource};
use oxideterm_update::{
    DEFAULT_RELEASE_HISTORY_PAGE_SIZE, NativeUpdateClient, ReleaseHistoryEntry, ReleaseHistoryPage,
};
use tokio::{runtime::Runtime, task::AbortHandle};

use super::SettingsWorkspaceEntity;

#[derive(Clone)]
pub enum ReleaseHistoryRequest {
    Open,
    Close,
    Refresh,
    LoadMore,
    Select(String),
    SelectAdjacent { delta: isize },
    SwitchSource(UpdateSource),
    OpenExternal(String),
}

pub(crate) struct ReleaseHistoryState {
    open: bool,
    presence: ExitPresence,
    exit_task: Option<Task<()>>,
    fetch_task: Option<Task<()>>,
    generation: u64,
    pub(crate) source: UpdateSource,
    last_configured_source: Option<UpdateSource>,
    pub(crate) entries: Vec<ReleaseHistoryEntry>,
    selected_tag: Option<String>,
    page: u32,
    pub(crate) has_more: bool,
    pub(crate) loading: bool,
    pub(crate) loading_more: bool,
    pub(crate) error: Option<String>,
    pub(crate) selection_revision: u64,
}

impl Default for ReleaseHistoryState {
    fn default() -> Self {
        Self {
            open: false,
            presence: ExitPresence::visible(),
            exit_task: None,
            fetch_task: None,
            generation: 0,
            source: UpdateSource::default(),
            last_configured_source: None,
            entries: Vec::new(),
            selected_tag: None,
            page: 0,
            has_more: false,
            loading: false,
            loading_more: false,
            error: None,
            selection_revision: 0,
        }
    }
}

impl ReleaseHistoryState {
    pub(crate) fn selected_index(&self) -> Option<usize> {
        let tag = self.selected_tag.as_deref()?;
        self.entries.iter().position(|entry| entry.tag_name == tag)
    }

    fn select(&mut self, tag: Option<String>) {
        if self.selected_tag != tag {
            self.selected_tag = tag;
            self.selection_revision = self.selection_revision.wrapping_add(1);
        }
    }

    fn reset_source(&mut self, source: UpdateSource) {
        self.source = source;
        self.entries.clear();
        self.select(None);
        self.error = None;
        self.page = 0;
        self.has_more = false;
    }

    fn cancel_fetch(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.fetch_task = None;
        self.loading = false;
        self.loading_more = false;
    }

    fn apply_page(&mut self, page: ReleaseHistoryPage) {
        self.source = page.source;
        self.page = page.page;
        self.has_more = page.has_more;
        if page.page == 1 {
            self.entries = page.entries;
        } else {
            let mut tags: HashSet<_> = self
                .entries
                .iter()
                .map(|entry| entry.tag_name.clone())
                .collect();
            self.entries.extend(
                page.entries
                    .into_iter()
                    .filter(|entry| tags.insert(entry.tag_name.clone())),
            );
        }
        if self.selected_index().is_none() {
            self.select(self.entries.first().map(|entry| entry.tag_name.clone()));
        }
    }
}

// Dropping a Tokio JoinHandle detaches it; the settings task must abort the request instead.
struct AbortHistoryFetch(AbortHandle);

impl Drop for AbortHistoryFetch {
    fn drop(&mut self) {
        self.0.abort();
    }
}

impl SettingsWorkspaceEntity {
    pub fn release_history_phase(&self) -> Option<ExitPhase> {
        self.release_history
            .open
            .then(|| self.release_history.presence.phase())
    }

    pub fn handle_release_history_request(
        &mut self,
        request: ReleaseHistoryRequest,
        configured_source: UpdateSource,
        update_proxy: UpdateProxySettings,
        runtime: Arc<Runtime>,
        exit_delay: Duration,
        cx: &mut Context<Self>,
    ) {
        let history = &mut self.release_history;
        if !matches!(request, ReleaseHistoryRequest::Open)
            && (!history.open || history.presence.phase() == ExitPhase::Exiting)
        {
            return;
        }
        match request {
            ReleaseHistoryRequest::Open => {
                history.exit_task = None;
                history.open = true;
                history.presence.reopen();
                let configured_changed = history.last_configured_source != Some(configured_source);
                if configured_changed {
                    history.last_configured_source = Some(configured_source);
                    if history.source != configured_source {
                        history.reset_source(configured_source);
                        history.cancel_fetch();
                    }
                }
                if history.entries.is_empty() && !history.loading && !history.loading_more {
                    self.fetch_release_history(1, update_proxy, runtime, cx);
                }
            }
            ReleaseHistoryRequest::Close => {
                self.close_release_history_dialog(exit_delay, cx);
                return;
            }
            ReleaseHistoryRequest::Refresh => {
                self.fetch_release_history(1, update_proxy, runtime, cx);
            }
            ReleaseHistoryRequest::LoadMore => {
                if history.loading || history.loading_more || !history.has_more {
                    return;
                }
                let page = history.page.saturating_add(1);
                self.fetch_release_history(page, update_proxy, runtime, cx);
            }
            ReleaseHistoryRequest::SwitchSource(source) => {
                if history.source == source {
                    return;
                }
                history.reset_source(source);
                self.fetch_release_history(1, update_proxy, runtime, cx);
            }
            ReleaseHistoryRequest::Select(tag) => {
                if history.entries.iter().any(|entry| entry.tag_name == tag) {
                    history.select(Some(tag));
                }
            }
            ReleaseHistoryRequest::SelectAdjacent { delta } => {
                if let Some(index) = history.selected_index() {
                    let next = index
                        .saturating_add_signed(delta)
                        .min(history.entries.len() - 1);
                    history.select(Some(history.entries[next].tag_name.clone()));
                }
            }
            ReleaseHistoryRequest::OpenExternal(_) => return,
        }
        cx.notify();
    }

    fn fetch_release_history(
        &mut self,
        page: u32,
        update_proxy: UpdateProxySettings,
        runtime: Arc<Runtime>,
        cx: &mut Context<Self>,
    ) {
        let history = &mut self.release_history;
        history.cancel_fetch();
        history.error = None;
        history.loading = page == 1;
        history.loading_more = page > 1;
        let generation = history.generation;
        let source = history.source;
        history.fetch_task = Some(cx.spawn(async move |settings, cx| {
            let worker = runtime.spawn(async move {
                let client = NativeUpdateClient::with_update_proxy(&update_proxy)?;
                client
                    .fetch_release_history(source, page, DEFAULT_RELEASE_HISTORY_PAGE_SIZE)
                    .await
            });
            let _abort_on_drop = AbortHistoryFetch(worker.abort_handle());
            let result = worker.await;
            let _ = settings.update(cx, |settings, cx| {
                let history = &mut settings.release_history;
                if history.generation != generation {
                    return;
                }
                history.fetch_task = None;
                history.loading = false;
                history.loading_more = false;
                match result {
                    Ok(Ok(page)) => history.apply_page(page),
                    _ => history.error = Some("settings_view.help.release_history_error".into()),
                }
                cx.notify();
            });
        }));
    }

    fn close_release_history_dialog(&mut self, delay: Duration, cx: &mut Context<Self>) {
        if delay.is_zero() {
            self.dismiss_release_history_dialog(cx);
            return;
        }
        let history = &mut self.release_history;
        let Some(generation) = history.presence.begin_exit() else {
            return;
        };
        history.exit_task = Some(cx.spawn(async move |settings, cx| {
            cx.background_executor().timer(delay).await;
            let _ = settings.update(cx, |settings, cx| {
                if settings.release_history.presence.finish_exit(generation) {
                    settings.dismiss_release_history_dialog(cx);
                }
            });
        }));
        cx.notify();
    }

    pub fn dismiss_release_history_dialog(&mut self, cx: &mut Context<Self>) {
        let history = &mut self.release_history;
        if history.open {
            history.open = false;
            history.exit_task = None;
            history.cancel_fetch();
            cx.notify();
        }
    }
}
