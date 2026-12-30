use super::*;
use oxideterm_editor_core::utf16::replace_utf16;
use oxideterm_gpui_terminal::{CastStep, CastStream};
use oxideterm_terminal_recording::{
    AsciicastRecording, IndexedCast, TerminalRecordingPlayback, TerminalRecordingSearchResult,
};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

mod render;

const CAST_SEARCH_DEBOUNCE: Duration = Duration::from_millis(120);

pub(in crate::workspace) struct TerminalCastPlayerState {
    playback: TerminalRecordingPlayback,
    pane: Option<gpui::Entity<TerminalPane>>,
    stream: CastStream,
    search_visible: bool,
    pub(super) search_focused: bool,
    pub(super) search_query: String,
    results: Arc<[TerminalRecordingSearchResult]>,
    search_generation: Arc<AtomicU64>,
    search_task: Option<gpui::Task<()>>,
    read_failed: bool,
}
impl TerminalCastPlayerState {
    fn new((recording, source): (AsciicastRecording, Arc<IndexedCast>)) -> Self {
        Self {
            stream: CastStream::new(source, recording.width, recording.height),
            playback: TerminalRecordingPlayback::new(recording),
            pane: None,
            search_visible: false,
            search_focused: false,
            search_query: String::new(),
            results: Arc::default(),
            search_generation: Default::default(),
            search_task: None,
            read_failed: false,
        }
    }
    fn with_pane(mut self, pane: gpui::Entity<TerminalPane>) -> Self {
        self.pane = Some(pane);
        self
    }
}
impl Drop for TerminalCastPlayerState {
    fn drop(&mut self) {
        self.search_generation.fetch_add(1, Ordering::Release);
    }
}

pub(in crate::workspace) struct TerminalCastRenderSnapshot {
    file_name: String,
    width: usize,
    height: usize,
    duration: f64,
    position: f64,
    playing: bool,
    speed: f64,
    pane: Option<gpui::Entity<TerminalPane>>,
    search_visible: bool,
    search_focused: bool,
    search_query: String,
    search_results: Arc<[TerminalRecordingSearchResult]>,
    read_failed: bool,
}

impl WorkspaceTerminalEntity {
    pub(in crate::workspace) fn cast_render_snapshot(&self) -> Option<TerminalCastRenderSnapshot> {
        let player = self.cast_player.as_ref()?;
        let recording = player.playback.recording();
        Some(TerminalCastRenderSnapshot {
            file_name: recording.file_name.clone(),
            width: recording.width,
            height: recording.height,
            duration: recording.duration,
            position: player.playback.position(),
            playing: player.playback.playing(),
            speed: player.playback.speed(),
            pane: player.pane.clone(),
            search_visible: player.search_visible,
            search_focused: player.search_focused,
            search_query: player.search_query.clone(),
            search_results: player.results.clone(),
            read_failed: player.read_failed,
        })
    }

    pub(in crate::workspace) fn cast_search_focused(&self) -> bool {
        self.cast_player
            .as_ref()
            .is_some_and(|player| player.search_focused)
    }

    pub(in crate::workspace) fn cast_search_query(&self) -> Option<&str> {
        self.cast_player
            .as_ref()
            .filter(|player| player.search_focused)
            .map(|player| player.search_query.as_str())
    }

    pub(in crate::workspace) fn open_cast_player(
        &mut self,
        player: TerminalCastPlayerState,
        cx: &mut Context<Self>,
    ) {
        self.cast_tick_generation = self.cast_tick_generation.saturating_add(1);
        self.cast_tick_scheduled = false;
        self.cast_tick_task = None;
        self.cast_seek_dragging = false;
        self.cast_player = Some(player);
        self.schedule_cast_tick(cx);
        cx.notify();
    }

    pub(in crate::workspace) fn close_cast_player(&mut self) -> bool {
        self.cast_load_generation.fetch_add(1, Ordering::Release);
        self.cast_load = None;
        let was_open = self.cast_player.take().is_some();
        if was_open {
            self.cast_tick_generation = self.cast_tick_generation.saturating_add(1);
            self.cast_tick_scheduled = false;
            // The entity owns the timer so closing playback cancels its async wake.
            self.cast_tick_task = None;
            self.cast_seek_dragging = false;
        }
        was_open
    }

    pub(in crate::workspace) fn toggle_cast_playback(&mut self, cx: &mut Context<Self>) {
        let should_schedule = self.cast_player.as_mut().is_some_and(|player| {
            player.playback.toggle_playing();
            player.playback.playing()
        });
        if should_schedule {
            self.schedule_cast_tick(cx);
        }
        cx.notify();
    }

    pub(in crate::workspace) fn set_cast_speed(&mut self, speed: f64, cx: &mut Context<Self>) {
        if let Some(player) = self.cast_player.as_mut() {
            player.playback.set_speed(speed);
            cx.notify();
        }
    }

    pub(in crate::workspace) fn seek_cast(&mut self, ratio: f64, cx: &mut Context<Self>) {
        let Some(player) = self.cast_player.as_mut() else {
            return;
        };
        let target = player.playback.recording().duration * ratio.clamp(0., 1.);
        self.seek_cast_time(target, cx);
    }

    fn seek_cast_time(&mut self, target: f64, cx: &mut Context<Self>) {
        let Some(player) = self.cast_player.as_mut() else {
            return;
        };
        player.playback.seek_time(target);
        self.schedule_cast_tick(cx);
        cx.notify();
    }

    pub(in crate::workspace) fn seek_cast_by_seconds(
        &mut self,
        seconds: f64,
        cx: &mut Context<Self>,
    ) {
        if let Some(player) = &self.cast_player {
            self.seek_cast_time(player.playback.position() + seconds, cx);
        }
    }

    pub(in crate::workspace) fn toggle_cast_search(&mut self, cx: &mut Context<Self>) -> bool {
        let (search_visible, cleared_query) = {
            let Some(player) = self.cast_player.as_mut() else {
                return false;
            };
            player.search_visible = !player.search_visible;
            player.search_focused = player.search_visible;
            let cleared_query = !player.search_visible;
            if cleared_query {
                player.search_query.clear();
            }
            (player.search_visible, cleared_query)
        };
        if cleared_query {
            self.update_cast_search(cx);
        }
        cx.notify();
        search_visible
    }

    pub(in crate::workspace) fn focus_cast_search(&mut self) -> bool {
        let Some(player) = self.cast_player.as_mut() else {
            return false;
        };
        player.search_focused = true;
        player.search_visible = true;
        true
    }

    pub(in crate::workspace) fn blur_cast_search(&mut self) -> bool {
        let Some(player) = self.cast_player.as_mut() else {
            return false;
        };
        let was_focused = player.search_focused;
        player.search_focused = false;
        was_focused
    }

    pub(in crate::workspace) fn replace_cast_search(
        &mut self,
        replacement_range: Option<std::ops::Range<usize>>,
        text: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(player) = self
            .cast_player
            .as_mut()
            .filter(|player| player.search_focused)
        else {
            return false;
        };
        replace_utf16(&mut player.search_query, replacement_range, text);
        self.update_cast_search(cx);
        true
    }

    pub(in crate::workspace) fn pop_cast_search(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(player) = self
            .cast_player
            .as_mut()
            .filter(|player| player.search_focused)
        else {
            return false;
        };
        if player.search_query.pop().is_none() {
            return false;
        }
        self.update_cast_search(cx);
        true
    }

    pub(in crate::workspace) fn cast_seek_dragging(&self) -> bool {
        self.cast_seek_dragging
    }

    pub(in crate::workspace) fn begin_cast_seek_drag(&mut self) {
        self.cast_seek_dragging = self.cast_player.is_some();
    }

    pub(in crate::workspace) fn finish_cast_seek_drag(&mut self) -> bool {
        let was_dragging = self.cast_seek_dragging;
        self.cast_seek_dragging = false;
        was_dragging
    }

    pub(in crate::workspace) fn set_cast_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.cast_hidden != visible {
            return;
        }
        self.cast_hidden = !visible;
        if !visible {
            self.cast_tick_generation = self.cast_tick_generation.wrapping_add(1);
            self.cast_tick_scheduled = false;
            self.cast_tick_task = None;
        } else if self.cast_player.is_some() {
            self.schedule_cast_tick(cx);
            cx.notify();
        }
    }

    fn schedule_cast_tick(&mut self, cx: &mut Context<Self>) {
        if self.cast_tick_scheduled || self.cast_hidden {
            return;
        }
        self.cast_tick_scheduled = true;
        let generation = self.cast_tick_generation;
        self.cast_tick_task = Some(cx.spawn(async move |terminal, cx| {
            let mut delay = Duration::from_millis(1);
            let mut page = None;
            loop {
                Timer::after(delay).await;
                let next = terminal
                    .update(cx, |owner, cx| {
                        if owner.cast_tick_generation != generation {
                            return None;
                        }
                        let player = owner.cast_player.as_mut()?;
                        if let Some((index, data)) = page.take() {
                            match data {
                                Ok(events) => player.stream.supply(index, events),
                                Err(_) => {
                                    player.read_failed = true;
                                }
                            }
                        }
                        if player.read_failed {
                            if player.playback.playing() {
                                player.playback.toggle_playing();
                            }
                            owner.cast_tick_scheduled = false;
                            cx.notify();
                            return None;
                        }
                        // Coalesce drag targets before moving the emulator.
                        if owner.cast_seek_dragging {
                            return Some((None, 16));
                        }
                        player.playback.advance_to_now();
                        let at = player.playback.position();
                        let end = at >= player.playback.recording().duration;
                        let step = if let Some(pane) = &player.pane {
                            pane.update(cx, |pane, cx| player.stream.drive(pane, at, end, cx))
                        } else {
                            CastStep::Idle
                        };
                        cx.notify();
                        match step {
                            CastStep::Read(index) => {
                                Some((Some((index, player.stream.source.clone())), 1))
                            }
                            CastStep::More => Some((None, 2)),
                            CastStep::Idle if player.playback.playing() => Some((None, 33)),
                            CastStep::Idle => {
                                owner.cast_tick_scheduled = false;
                                None
                            }
                        }
                    })
                    .ok()
                    .flatten();
                let Some((load, ms)) = next else {
                    break;
                };
                delay = Duration::from_millis(ms);
                if let Some((index, source)) = load {
                    page = Some((
                        index,
                        cx.background_executor()
                            .spawn(async move { source.page(index) })
                            .await,
                    ));
                }
            }
        }));
    }

    fn update_cast_search(&mut self, cx: &mut Context<Self>) {
        let Some(player) = self.cast_player.as_mut() else {
            return;
        };
        let token = player.search_generation.clone();
        let generation = token.fetch_add(1, Ordering::AcqRel) + 1;
        player.search_task = None;
        player.results = Arc::default();
        let query = player.search_query.clone();
        if let Some(pane) = &player.pane {
            pane.update(cx, |pane, cx| {
                pane.set_search_query((!query.is_empty()).then(|| query.clone()), Some(0), cx);
            });
        }
        cx.notify();
        if query.trim().is_empty() {
            return;
        }
        let source = player.stream.source.clone();
        player.search_task = Some(cx.spawn(async move |terminal, cx| {
            cx.background_executor().timer(CAST_SEARCH_DEBOUNCE).await;
            if token.load(Ordering::Acquire) != generation {
                return;
            }
            let results = cx
                .background_executor()
                .spawn(async move {
                    source.search(&query, || token.load(Ordering::Acquire) != generation)
                })
                .await;
            let _ = terminal.update(cx, |owner, cx| {
                if let Some(player) = owner.cast_player.as_mut()
                    && player.search_generation.load(Ordering::Acquire) == generation
                {
                    match results {
                        Ok(hits) => player.results = hits.into(),
                        Err(_) => player.read_failed = true,
                    }
                    cx.notify();
                }
            });
        }));
    }
}

impl WorkspaceApp {
    pub(super) fn open_terminal_cast_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(SharedString::from(
                self.i18n.t("terminal.recording.open_cast"),
            )),
        });
        let window_handle = window.window_handle();
        let token = self.terminal.read(cx).cast_load_generation.clone();
        let generation = token.fetch_add(1, Ordering::AcqRel) + 1;
        let task = cx.spawn(async move |weak, cx| {
            let Ok(Ok(Some(paths))) = receiver.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let cancel = token.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    IndexedCast::open(&path, || {
                        cancel.load(Ordering::Acquire) != generation
                            || Arc::strong_count(&cancel) == 1
                    })
                })
                .await
                .map(TerminalCastPlayerState::new);
            if token.load(Ordering::Acquire) != generation {
                return;
            }
            let _ = cx.update_window(window_handle, |_, window, cx| {
                let _ = weak.update(cx, |this, cx| {
                    match result {
                        Ok(player) => {
                            this.open_terminal_cast_player(player, window, cx);
                        }
                        Err(error) => {
                            this.push_workspace_notice(
                                TerminalNotice {
                                    title: this.i18n.t("terminal.recording.open_failed"),
                                    description: Some(error),
                                    status_text: None,
                                    progress: None,
                                    variant: TerminalNoticeVariant::Error,
                                },
                                cx,
                            );
                        }
                    }
                    cx.notify();
                });
            });
        });
        self.terminal
            .update(cx, |owner, _| owner.cast_load = Some(task));
    }

    fn open_terminal_cast_player(
        &mut self,
        player: TerminalCastPlayerState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let preferences =
            self.prepare_terminal_preferences_for_tab_kind(&TabKind::LocalTerminal, cx);
        let cols = player.playback.recording().width;
        let rows = player.playback.recording().height;
        let pane = cx.new(|cx| {
            let mut pane =
                TerminalPane::new_recording_playback(cols, rows, preferences, window, cx)
                    .expect("recording playback terminal should not spawn a PTY");
            pane.use_recorded_grid();
            pane
        });
        self.terminal.update(cx, |terminal, cx| {
            terminal.open_cast_player(player.with_pane(pane), cx);
        });
    }

    pub(super) fn close_terminal_cast_player(&mut self, cx: &mut Context<Self>) {
        if self
            .terminal
            .update(cx, |terminal, _cx| terminal.close_cast_player())
        {
            self.ime_marked_text = None;
            self.clear_ime_selection();
            cx.notify();
        }
    }

    pub(super) fn toggle_terminal_cast_playback(&mut self, cx: &mut Context<Self>) {
        self.terminal
            .update(cx, |terminal, cx| terminal.toggle_cast_playback(cx));
    }

    pub(super) fn set_terminal_cast_speed(&mut self, speed: f64, cx: &mut Context<Self>) {
        self.terminal
            .update(cx, |terminal, cx| terminal.set_cast_speed(speed, cx));
    }

    pub(super) fn seek_terminal_cast(&mut self, ratio: f64, cx: &mut Context<Self>) {
        self.terminal
            .update(cx, |terminal, cx| terminal.seek_cast(ratio, cx));
    }

    pub(super) fn seek_terminal_cast_by_seconds(&mut self, seconds: f64, cx: &mut Context<Self>) {
        self.terminal.update(cx, |terminal, cx| {
            terminal.seek_cast_by_seconds(seconds, cx)
        });
    }

    pub(super) fn update_terminal_cast_seek_drag(
        &mut self,
        event: &MouseMoveEvent,
        cx: &mut Context<Self>,
    ) {
        if self.terminal.read(cx).cast_seek_dragging() {
            self.apply_terminal_cast_seek_from_x(f32::from(event.position.x), cx);
        }
    }

    pub(super) fn finish_terminal_cast_seek_drag(&mut self, cx: &mut Context<Self>) {
        if self
            .terminal
            .update(cx, |terminal, _cx| terminal.finish_cast_seek_drag())
        {
            cx.notify();
        }
    }

    fn apply_terminal_cast_seek_from_x(&mut self, x: f32, cx: &mut Context<Self>) {
        let Some(anchor) = self
            .select_anchors
            .get(&SelectAnchorId::TerminalCastSeekbar)
        else {
            return;
        };
        let left = f32::from(anchor.bounds.left());
        let width = f32::from(anchor.bounds.size.width).max(1.0);
        self.seek_terminal_cast(((x - left) / width) as f64, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::super::terminal_entity::tests::new_terminal_entity;
    use super::*;
    use gpui::TestAppContext;

    fn sample_cast_player() -> TerminalCastPlayerState {
        // Keep the fixture long enough for playback to remain active while its timer is pending.
        let cast = concat!(
            "{\"version\":2,\"width\":80,\"height\":24,\"duration\":2.0}\n",
            "[0.5,\"o\",\"hello world\"]\n"
        );
        TerminalCastPlayerState::new(
            IndexedCast::read("demo.cast".to_owned(), std::io::Cursor::new(cast), || false)
                .unwrap(),
        )
    }

    #[gpui::test]
    fn cast_state_and_pending_tick_are_released_by_the_entity(cx: &mut TestAppContext) {
        let terminal = new_terminal_entity(cx);
        terminal.update(cx, |terminal, cx| {
            terminal.open_cast_player(sample_cast_player(), cx);
            terminal.toggle_cast_search(cx);
            assert!(terminal.replace_cast_search(None, "world", cx));
        });
        // Arm the search timer, then finish the query before starting the playback clock.
        cx.run_until_parked();
        cx.executor().advance_clock(CAST_SEARCH_DEBOUNCE);
        cx.run_until_parked();
        terminal.update(cx, |terminal, cx| {
            terminal.begin_cast_seek_drag();
            terminal.toggle_cast_playback(cx);
        });

        let active_generation = terminal.read_with(cx, |terminal, _cx| {
            let snapshot = terminal
                .cast_render_snapshot()
                .expect("cast player should be open");
            assert!(snapshot.playing);
            assert!(snapshot.search_visible);
            assert!(snapshot.search_focused);
            assert_eq!(snapshot.search_query, "world");
            assert_eq!(
                snapshot
                    .search_results
                    .iter()
                    .map(|hit| hit.snippet.as_str())
                    .collect::<Vec<_>>(),
                ["hello world"]
            );
            assert!(terminal.cast_seek_dragging);
            assert!(terminal.cast_tick_scheduled);
            assert!(terminal.cast_tick_task.is_some());
            terminal.cast_tick_generation
        });

        terminal.update(cx, |terminal, cx| {
            terminal.set_cast_visible(false, cx);
            assert!(terminal.cast_tick_task.is_none());
            assert!(terminal.cast_render_snapshot().unwrap().playing);
            terminal.set_cast_visible(true, cx);
            assert!(terminal.cast_tick_task.is_some());
            assert!(terminal.close_cast_player());
        });
        terminal.read_with(cx, |terminal, _cx| {
            assert!(terminal.cast_player.is_none());
            assert!(!terminal.cast_seek_dragging);
            assert!(!terminal.cast_tick_scheduled);
            assert!(terminal.cast_tick_task.is_none());
            assert!(terminal.cast_tick_generation > active_generation);
        });
    }
}
