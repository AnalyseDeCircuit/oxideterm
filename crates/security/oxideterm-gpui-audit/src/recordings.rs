use std::{
    collections::VecDeque,
    sync::Arc,
    time::{Duration, Instant},
};

use gpui::{
    AnyElement, Bounds, Context, Entity, MouseButton, MouseDownEvent, Pixels, Timer,
    UniformListScrollHandle, Window, canvas, div, prelude::*, px, relative, rgb,
};
use oxideterm_audit::{
    AuditCategory, AuditOperation, AuditOutcome, AuditSource, RecordingPage, RecordingState,
    RecordingSummary, StoredRecordingFrame, StoredRecordingFrameKind,
};
use oxideterm_gpui_terminal::TerminalPane;
use oxideterm_gpui_ui::{
    button::{ButtonOptions, ButtonRadius, ButtonSize, ButtonVariant, ToolbarButtonOptions},
    icons::LucideIcon,
    virtual_list::{TauriVirtualListSpec, tauri_virtual_uniform_list},
};
use parking_lot::Mutex;

use super::{AUDIT_ROW_HEIGHT, AuditPage, AuditView, audit_time};

#[derive(Default)]
pub(super) struct AuditRecordings {
    items: Arc<Vec<Arc<RecordingSummary>>>,
    pub(super) cursors: Vec<Option<(i64, String)>>,
    next_cursor: Option<(i64, String)>,
    session_id: Option<String>,
    pub(super) player: Option<AuditPlayer>,
    playback_task: Option<gpui::Task<()>>,
}

pub(super) struct AuditPlayer {
    resume: async_channel::Sender<()>,
    recording: Arc<RecordingSummary>,
    pane: Entity<TerminalPane>,
    pending: VecDeque<StoredRecordingFrame>,
    cursor: Option<i64>,
    eof: bool,
    playing: bool,
    buffering: bool,
    gaps: bool,
    position_ms: i64,
    seek_to_ms: Option<i64>,
    speed: u32,
    last_tick: Instant,
    generation: u64,
    poll_after: Instant,
    view_operation: Option<AuditOperation>,
    ended_at_ms: Option<i64>,
}

const ACTIVE_RECORDING_POLL_INTERVAL: Duration = Duration::from_millis(500);

fn due_recording_frames(
    pending: &mut VecDeque<StoredRecordingFrame>,
    started_at_ms: i64,
    position_ms: i64,
    seek_to_ms: Option<i64>,
    playing: bool,
) -> Vec<StoredRecordingFrame> {
    if !playing && seek_to_ms.is_none() {
        return Vec::new();
    }
    let until = seek_to_ms.unwrap_or(position_ms);
    let mut frames = Vec::new();
    let mut consumed_bytes = 0;
    while frames.len() < 256
        && pending
            .front()
            .is_some_and(|frame| frame.occurred_at_ms.saturating_sub(started_at_ms) <= until)
    {
        let frame = pending.pop_front().expect("front was present");
        consumed_bytes += match &frame.kind {
            StoredRecordingFrameKind::Output(bytes) => bytes.len(),
            _ => 16,
        };
        frames.push(frame);
        if consumed_bytes >= 64 * 1024 {
            break;
        }
    }
    frames
}

fn page_cursor(page: &RecordingPage, previous: Option<i64>) -> Option<i64> {
    page.next_cursor.or_else(|| {
        page.chunks
            .iter()
            .map(|chunk| chunk.sequence)
            .chain(page.expired_sequences.iter().copied())
            .max()
            .or(previous)
    })
}

fn recording_eof(page: &RecordingPage) -> bool {
    page.next_cursor.is_none() && page.state != RecordingState::InProgress
}

impl AuditView {
    pub(super) fn render_audit_view_switcher(&self, cx: &Context<Self>) -> AnyElement {
        oxideterm_gpui_ui::semantic_surface(
            &self.tokens,
            oxideterm_gpui_ui::SurfaceOptions::new(oxideterm_gpui_ui::SurfaceKind::InsetGroup)
                .padding(oxideterm_gpui_ui::SurfacePadding::None)
                .has_background_image(self.has_background),
        )
        .flex()
        .items_center()
        .gap(px(2.0))
        .p(px(2.0))
        .child(self.audit_view_button(AuditPage::Events, cx))
        .child(self.audit_view_button(AuditPage::Sessions, cx))
        .child(self.audit_view_button(AuditPage::Recordings, cx))
        .into_any_element()
    }

    pub(super) fn audit_view_button(&self, view: AuditPage, cx: &Context<Self>) -> AnyElement {
        let (label, icon) = match view {
            AuditPage::Events => ("event_log.audit.title", LucideIcon::History),
            AuditPage::Sessions => ("event_log.sessions.title", LucideIcon::Terminal),
            AuditPage::Recordings => ("event_log.recordings.title", LucideIcon::Play),
        };
        let active = self.audit.view == view;
        let modern = self.tokens.is_modern_shell();
        let theme = self.tokens.ui;
        let active_bg = if modern {
            if theme.is_light() {
                rgb(theme.bg_card)
            } else {
                rgb(theme.bg_elevated)
            }
        } else {
            gpui::rgba((theme.accent << 8) | 0x1F)
        };
        let active_border = if modern {
            oxideterm_gpui_ui::control_border_color(&self.tokens)
        } else {
            gpui::rgba((theme.accent << 8) | 0x52)
        };
        self.workspace_toolbar_action_button(
            self.i18n.t(label),
            Some(Self::render_lucide_icon(
                icon,
                14.0,
                rgb(if active {
                    theme.accent
                } else {
                    theme.text_muted
                }),
            )),
            ToolbarButtonOptions {
                button: ButtonOptions {
                    variant: ButtonVariant::Ghost,
                    size: ButtonSize::Sm,
                    radius: ButtonRadius::Sm,
                    disabled: false,
                },
                background: active.then_some(active_bg),
                border: active.then_some(active_border),
                text_color: Some(rgb(if active {
                    theme.accent
                } else {
                    theme.text_muted
                })),
                hover_background: Some(if active {
                    active_bg
                } else if modern {
                    oxideterm_gpui_ui::control_soft_hover_color(&self.tokens)
                } else {
                    rgb(theme.bg_hover)
                }),
                hover_text_color: Some(rgb(if active { theme.accent } else { theme.text })),
                ..Default::default()
            },
            cx.listener(move |this, _, _, cx| {
                if this.audit.view != view {
                    this.audit.policy_draft = None;
                    this.blur_input(cx);
                }
                this.audit.view = view;
                this.audit.open_filter = None;
                this.stop_audit_recording_playback();
                if view == AuditPage::Recordings {
                    this.audit.recordings.session_id = None;
                }
                this.refresh_audit(true, cx);
                cx.stop_propagation();
            }),
        )
        .into_any_element()
    }

    pub(super) fn stop_audit_recording_playback(&mut self) {
        self.audit.recordings.playback_task = None;
        self.audit.recordings.player = None;
    }

    pub fn hide_audit_page(&mut self, cx: &mut Context<Self>) {
        self.audit.active_query = None;
        if self.audit.observing_revisions {
            self.start_audit_delivery(false, cx);
        }
        self.blur_input(cx);
        let filter_closed = self.audit.open_filter.take().is_some();
        if self.audit.recordings.playback_task.is_none() && self.audit.task.is_none() {
            if filter_closed {
                cx.notify();
            }
            return;
        }
        self.stop_audit_recording_playback();
        self.audit.task = None;
        self.audit.generation += 1;
        self.audit.loading = false;
        cx.notify();
    }

    pub(super) fn open_session_recordings(&mut self, session_id: String, cx: &mut Context<Self>) {
        self.stop_audit_recording_playback();
        self.audit.recordings.session_id = Some(session_id);
        self.audit.view = AuditPage::Recordings;
        self.audit.policy_draft = None;
        self.blur_input(cx);
        self.refresh_audit_recordings(true, cx);
    }

    pub(super) fn refresh_audit_recordings(&mut self, reset: bool, cx: &mut Context<Self>) {
        if reset || self.audit.recordings.cursors.is_empty() {
            self.audit.recordings.cursors = vec![None];
        }
        let Some(client) = self.audit.client.clone() else {
            return;
        };
        let before = self.audit.recordings.cursors.last().cloned().flatten();
        let session_id = self.audit.recordings.session_id.clone();
        self.audit.requested_health = Some(client.health());
        self.audit.generation += 1;
        let generation = self.audit.generation;
        self.audit.loading = true;
        self.audit.error = None;
        self.audit.task = Some(cx.spawn(async move |weak, cx| {
            let policy = client.policy().await;
            let result = match session_id {
                Some(session_id) => {
                    client
                        .list_recordings_for_session(session_id, before, 100)
                        .await
                }
                None => client.list_recordings(before, 100).await,
            };
            let _ = weak.update(cx, |this, cx| {
                if this.audit.generation != generation {
                    return;
                }
                this.audit.loading = false;
                if let Ok(policy) = policy {
                    this.audit.policy = policy;
                }
                match result {
                    Ok(page) => {
                        this.audit.recordings.items =
                            Arc::new(page.recordings.into_iter().map(Arc::new).collect());
                        this.audit.recordings.next_cursor = page.next_cursor;
                        if reset {
                            this.audit.scroll = UniformListScrollHandle::new();
                        }
                    }
                    Err(error) => this.audit.error = Some(error),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn toggle_audit_recording(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.audit.settings_task.is_some() {
            return;
        }
        let mut policy = self.audit.policy;
        if policy.record_output {
            policy.record_output = false;
            self.save_audit_policy(policy, cx);
            return;
        }
        self.audit.open_filter = None;
        self.audit.confirm_dialog = Some(super::AuditConfirmDialog::EnableRecording);
        window.focus(&self.inputs.focus, cx);
        cx.notify();
    }

    fn open_audit_recording(
        &mut self,
        recording: Arc<RecordingSummary>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(client) = self.audit.client.clone() else {
            return;
        };
        let Some(pane) = (self.bindings.playback)(window, cx) else {
            return;
        };
        let mut context = oxideterm_audit::AuditContext::new(client.clone(), AuditSource::User);
        context.session_id = Some(recording.details.session_id.clone());
        let view_operation = context.operation(
            AuditCategory::Audit,
            "audit_content_view",
            Some(&recording.id),
        );
        let (resume, wake) = async_channel::bounded(1);
        self.audit.recordings.player = Some(AuditPlayer {
            resume,
            ended_at_ms: recording.ended_at_ms,
            gaps: recording.has_expired_content
                || matches!(
                    recording.state,
                    RecordingState::Gaps | RecordingState::Interrupted | RecordingState::Expired
                ),
            recording,
            pane,
            pending: VecDeque::new(),
            cursor: None,
            eof: false,
            playing: true,
            buffering: true,
            position_ms: 0,
            seek_to_ms: None,
            speed: 1,
            last_tick: Instant::now(),
            generation: 0,
            poll_after: Instant::now(),
            view_operation: Some(view_operation),
        });
        self.audit.recordings.playback_task = Some(cx.spawn(async move |weak, cx| {
            loop {
                Timer::after(Duration::from_millis(16)).await;
                let Ok((request, idle)) = weak.update(cx, |this, cx| {
                    let Some(player) = this.audit.recordings.player.as_mut() else {
                        return (None, true);
                    };
                    let was_playing = player.playing;
                    let was_seeking = player.seek_to_ms.is_some();
                    let elapsed = player.last_tick.elapsed().as_millis().min(250) as i64;
                    player.last_tick = Instant::now();
                    if player.playing && !player.buffering {
                        player.position_ms += elapsed * i64::from(player.speed);
                    }
                    let frames = due_recording_frames(
                        &mut player.pending,
                        player.recording.started_at_ms,
                        player.position_ms,
                        player.seek_to_ms,
                        player.playing,
                    );
                    for frame in frames {
                        match frame.kind {
                            StoredRecordingFrameKind::Output(bytes) => {
                                player
                                    .pane
                                    .update(cx, |pane, cx| pane.feed_recording_output(&bytes, cx));
                            }
                            StoredRecordingFrameKind::Resize { columns, rows } => {
                                player.pane.update(cx, |pane, cx| {
                                    pane.resize_recording_playback(
                                        columns as usize,
                                        rows as usize,
                                        cx,
                                    )
                                })
                            }
                            StoredRecordingFrameKind::Gap { .. } => player.gaps = true,
                        }
                    }
                    if let Some(target) = player.seek_to_ms {
                        if player.pending.front().is_some_and(|f| {
                            f.occurred_at_ms
                                .saturating_sub(player.recording.started_at_ms)
                                > target
                        }) || (player.eof && player.pending.is_empty())
                        {
                            player.position_ms = target;
                            player.seek_to_ms = None;
                        }
                    }
                    if player.eof && player.pending.is_empty() {
                        player.playing = false;
                        player.buffering = false;
                    }
                    let request = if player.pending.is_empty()
                        && !player.eof
                        && (player.playing
                            || player.seek_to_ms.is_some()
                            || player.view_operation.is_some())
                        && Instant::now() >= player.poll_after
                    {
                        player.buffering = true;
                        Some((
                            player.recording.id.clone(),
                            player.cursor,
                            player.generation,
                        ))
                    } else {
                        None
                    };
                    if was_playing || was_seeking || request.is_some() {
                        cx.notify();
                    }
                    (
                        request,
                        !player.playing
                            && player.seek_to_ms.is_none()
                            && player.view_operation.is_none(),
                    )
                }) else {
                    break;
                };
                if idle && wake.recv().await.is_err() {
                    break;
                }
                if let Some((id, cursor, generation)) = request {
                    let result = client
                        .read_recording_page(id.clone(), cursor, None, 4)
                        .await;
                    let _ = weak.update(cx, |this, cx| {
                        let Some(player) = this.audit.recordings.player.as_mut().filter(|p| {
                            p.recording.id == id && p.cursor == cursor && p.generation == generation
                        }) else {
                            return;
                        };
                        player.last_tick = Instant::now();
                        player.buffering = false;
                        match result {
                            Ok(page) => {
                                player.ended_at_ms = page.ended_at_ms;
                                if let Some(operation) = player.view_operation.take() {
                                    operation.finish(
                                        AuditOutcome::Succeeded,
                                        oxideterm_audit::AuditEvidence::Protocol,
                                        None,
                                        None,
                                    );
                                }
                                player.gaps |= !page.expired_sequences.is_empty();
                                let at_tail = page.next_cursor.is_none();
                                player.eof = recording_eof(&page);
                                player.cursor = page_cursor(&page, player.cursor);
                                player.poll_after = if at_tail {
                                    Instant::now() + ACTIVE_RECORDING_POLL_INTERVAL
                                } else {
                                    Instant::now()
                                };
                                player.pending = page
                                    .chunks
                                    .into_iter()
                                    .flat_map(|chunk| chunk.frames)
                                    .collect();
                            }
                            Err(error) => {
                                if let Some(operation) = player.view_operation.take() {
                                    operation.finish(
                                        AuditOutcome::Failed,
                                        oxideterm_audit::AuditEvidence::Protocol,
                                        None,
                                        None,
                                    );
                                }
                                this.audit.error = Some(error);
                                player.playing = false;
                                player.eof = true;
                                player.seek_to_ms = None;
                                player.gaps = true;
                            }
                        }
                        cx.notify();
                    });
                }
            }
        }));
        cx.notify();
    }

    fn seek_audit_recording(&mut self, target_ms: i64, cx: &mut Context<Self>) {
        if let Some(player) = &mut self.audit.recordings.player {
            let target = target_ms.max(0);
            // Preserve parser/grid state and already decoded frames on forward seeks.
            // A restart or backward seek must reconstruct terminal state from the beginning.
            if target == 0 || target < player.seek_to_ms.unwrap_or(player.position_ms) {
                player
                    .pane
                    .update(cx, |pane, cx| pane.reset_recording_playback(80, 24, cx));
                player.generation += 1;
                player.pending.clear();
                player.cursor = None;
                player.eof = false;
                player.position_ms = 0;
            }
            player.buffering = player.pending.is_empty() && !player.eof;
            player.poll_after = Instant::now();
            player.seek_to_ms = Some(target);
            let _ = player.resume.try_send(());
            player.last_tick = Instant::now();
        }
        cx.notify();
    }

    pub(super) fn render_audit_recordings(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.tokens.ui;
        let state = &self.audit.recordings;
        let body = if let Some(player) = &state.player {
            let duration = player
                .ended_at_ms
                .unwrap_or_else(|| chrono::Utc::now().timestamp_millis())
                .saturating_sub(player.recording.started_at_ms)
                .max(1);
            let seek_width = Arc::new(Mutex::new(None::<Bounds<Pixels>>));
            let bounds = seek_width.clone();
            let controls = div()
                .flex_none()
                .px_3()
                .py_2()
                .flex()
                .items_center()
                .gap_2()
                .child(self.audit_icon_button(
                    if player.playing {
                        LucideIcon::Pause
                    } else {
                        LucideIcon::Play
                    },
                    if player.playing {
                        "event_log.recordings.pause"
                    } else {
                        "event_log.recordings.play"
                    },
                    false,
                    |this, _, _, cx| {
                        if let Some(p) = &mut this.audit.recordings.player {
                            p.playing = !p.playing;
                            if p.playing {
                                let _ = p.resume.try_send(());
                            }
                            p.last_tick = Instant::now();
                        }
                        cx.notify();
                    },
                    cx,
                ))
                .child(self.audit_icon_button(
                    LucideIcon::RotateCcw,
                    "event_log.recordings.restart",
                    false,
                    |this, _, _, cx| this.seek_audit_recording(0, cx),
                    cx,
                ))
                .child(div().flex_none().child(format!(
                    "{} / {}",
                    duration_text(player.position_ms),
                    duration_text(duration)
                )))
                .child(
                    div()
                        .id("audit-recording-timeline")
                        .flex_1()
                        .h(px(24.0))
                        .relative()
                        .cursor_pointer()
                        .child(
                            div()
                                .absolute()
                                .top(px(10.0))
                                .w_full()
                                .h(px(4.0))
                                .rounded_full()
                                .bg(rgb(theme.border)),
                        )
                        .child(
                            div()
                                .absolute()
                                .top(px(10.0))
                                .w(relative(
                                    (player.position_ms as f32 / duration as f32).clamp(0.0, 1.0),
                                ))
                                .h(px(4.0))
                                .rounded_full()
                                .bg(rgb(theme.accent)),
                        )
                        .child(
                            canvas(
                                move |b, _, _| {
                                    *bounds.lock() = Some(b);
                                },
                                |_, _, _, _| {},
                            )
                            .absolute()
                            .size_full(),
                        )
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                                if let Some(b) = *seek_width.lock() {
                                    let ratio = (f32::from(event.position.x - b.left())
                                        / f32::from(b.size.width).max(1.0))
                                    .clamp(0.0, 1.0);
                                    this.seek_audit_recording((ratio * duration as f32) as i64, cx);
                                }
                                cx.stop_propagation();
                            }),
                        ),
                )
                .child(self.workspace_toolbar_action_button(
                    format!("{}×", player.speed),
                    None,
                    ToolbarButtonOptions::default(),
                    cx.listener(|this, _, _, cx| {
                        if let Some(p) = &mut this.audit.recordings.player {
                            p.speed = match p.speed {
                                1 => 2,
                                2 => 4,
                                _ => 1,
                            };
                        }
                        cx.notify();
                    }),
                ))
                .child(self.audit_icon_button(
                    LucideIcon::X,
                    "common.actions.close",
                    false,
                    |this, _, _, cx| {
                        this.stop_audit_recording_playback();
                        cx.notify();
                    },
                    cx,
                ));
            div()
                .flex_1()
                .min_h(px(0.0))
                .flex()
                .flex_col()
                .child(controls)
                .when(player.gaps, |v| {
                    v.child(
                        div()
                            .px_3()
                            .py_1()
                            .text_color(rgb(theme.warning))
                            .child(self.i18n.t("event_log.recordings.gaps")),
                    )
                })
                .when(player.buffering || player.seek_to_ms.is_some(), |v| {
                    v.child(
                        div()
                            .px_3()
                            .py_1()
                            .text_color(rgb(theme.text_muted))
                            .child(self.i18n.t("event_log.audit.loading")),
                    )
                })
                .child(
                    div()
                        .flex_1()
                        .min_h(px(0.0))
                        .overflow_hidden()
                        .child(player.pane.clone()),
                )
                .into_any_element()
        } else if state.items.is_empty() {
            oxideterm_gpui_ui::empty_state(
                &self.tokens,
                Self::render_lucide_icon(LucideIcon::History, 20.0, rgb(theme.accent)),
                self.i18n.t(if self.audit.loading {
                    "event_log.audit.loading"
                } else {
                    "event_log.recordings.empty"
                }),
                None,
                None,
            )
            .into_any_element()
        } else {
            let items = state.items.clone();
            let owner = cx.entity();
            tauri_virtual_uniform_list("audit-recording-list", items.len(), self.audit.scroll.clone(), TauriVirtualListSpec::new(px(AUDIT_ROW_HEIGHT), 4), move |range, _, app| owner.update(app, |this, cx| {
                range.filter_map(|index| items.get(index).map(|recording| {
                    let recording = recording.clone();
                    let seam = if this.tokens.is_modern_shell() {
                        oxideterm_gpui_ui::hairline_divider_color(&this.tokens, false)
                    } else {
                        rgb(theme.border)
                    };
                    let row_hover = if this.tokens.is_modern_shell() {
                        oxideterm_gpui_ui::control_soft_hover_color(&this.tokens)
                    } else {
                        rgb(theme.bg_hover)
                    };
                    let state_tone = match recording.state {
                        RecordingState::InProgress => oxideterm_gpui_ui::StatusTone::Accent,
                        RecordingState::Finished => oxideterm_gpui_ui::StatusTone::Success,
                        RecordingState::Interrupted | RecordingState::Gaps => {
                            oxideterm_gpui_ui::StatusTone::Warning
                        }
                        RecordingState::Expired => oxideterm_gpui_ui::StatusTone::Neutral,
                    };
                    div().id(("audit-recording", index)).w_full().h(px(AUDIT_ROW_HEIGHT)).px_3().flex().items_center().gap_3().border_b_1().border_color(seam).hover(move |v| v.bg(row_hover)).cursor_pointer()
                        .child(Self::render_lucide_icon(LucideIcon::Play, 16.0, rgb(theme.text_muted)))
                        .child(div().flex_1().min_w(px(0.0)).flex().flex_col().gap_1()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w(px(0.0))
                                            .truncate()
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .text_color(rgb(theme.text_heading))
                                            .child(
                                                recording
                                                    .details
                                                    .endpoint
                                                    .as_ref()
                                                    .map(|s| {
                                                        oxideterm_gpui_ui::mask_if_privacy_endpoint(
                                                            s,
                                                        )
                                                    })
                                                    .unwrap_or_else(|| {
                                                        this.i18n
                                                            .t("event_log.audit.unknown_target")
                                                    }),
                                            ),
                                    )
                                    .child(oxideterm_gpui_ui::status_pill(
                                        &this.tokens,
                                        this.i18n.t(recording_state_key(recording.state)),
                                        oxideterm_gpui_ui::StatusPillOptions::new(state_tone).compact(),
                                    )),
                            )
                            .child(div().truncate().text_color(rgb(theme.text_muted)).text_size(px(this.tokens.metrics.ui_text_xs)).child(audit_time(recording.started_at_ms))))
                        .on_mouse_down(MouseButton::Left, cx.listener(move |this, _, window, cx| { this.open_audit_recording(recording.clone(), window, cx); cx.stop_propagation(); }))
                        .into_any_element()
                })).collect()
            })).into_any_element()
        };
        let seam = if self.tokens.is_modern_shell() {
            oxideterm_gpui_ui::hairline_divider_color(&self.tokens, false)
        } else {
            rgb(theme.border)
        };
        div()
            .flex_1()
            .min_h(px(0.0))
            .min_w(px(0.0))
            .flex()
            .flex_col()
            .text_color(rgb(theme.text))
            .text_size(px(self.tokens.metrics.ui_text_sm))
            .child(
                div()
                    .flex_none()
                    .min_h(px(40.0))
                    .px_3()
                    .py_1()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .border_b_1()
                    .border_color(seam)
                    .child(self.render_audit_view_switcher(cx))
                    .child(div().flex_1())
                    .child(self.render_audit_toggle(cx))
                    .child(self.audit_icon_button(
                        LucideIcon::Settings,
                        "event_log.audit.settings",
                        false,
                        |this, _, _, cx| {
                            this.toggle_settings(cx);
                        },
                        cx,
                    ))
                    .child(self.audit_icon_button(
                        LucideIcon::RefreshCw,
                        "event_log.audit.refresh",
                        self.audit.loading,
                        |this, _, _, cx| this.refresh_audit_recordings(true, cx),
                        cx,
                    )),
            )
            .when(self.audit.settings_open, |v| {
                v.child(
                    div()
                        .flex_none()
                        .px_3()
                        .py_2()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .border_b_1()
                        .border_color(seam)
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap_3()
                                .child(
                                    oxideterm_gpui_ui::checkbox::checkbox(
                                        &self.tokens,
                                        "audit-record-output",
                                        self.i18n.t("event_log.recordings.enable"),
                                        self.audit.policy.record_output,
                                    )
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, window, cx| {
                                            this.toggle_audit_recording(window, cx);
                                            cx.stop_propagation();
                                        }),
                                    ),
                                )
                                .child(self.render_audit_policy_inputs(cx)),
                        )
                        .child(
                            div()
                                .text_size(px(self.tokens.metrics.ui_text_xs))
                                .text_color(rgb(theme.text_muted))
                                .child(self.i18n.t("event_log.recordings.scope")),
                        ),
                )
            })
            .when(!self.audit.policy.enabled, |v| {
                v.child(
                    div()
                        .px_3()
                        .py_2()
                        .text_color(rgb(theme.warning))
                        .child(self.i18n.t("event_log.recordings.audit_disabled")),
                )
            })
            .when(self.audit.error.is_some(), |v| {
                v.child(
                    div()
                        .px_3()
                        .py_2()
                        .text_color(rgb(theme.error))
                        .child(self.i18n.t("event_log.audit.unavailable")),
                )
            })
            .child(body)
            .when(state.player.is_none(), |v| {
                v.child(
                    div()
                        .flex_none()
                        .h(px(36.0))
                        .px_3()
                        .flex()
                        .items_center()
                        .gap_2()
                        .border_t_1()
                        .border_color(seam)
                        .text_size(px(self.tokens.metrics.ui_text_xs))
                        .text_color(rgb(theme.text_muted))
                        .child({
                            let page = state.cursors.len().to_string();
                            self.i18n.t_count_with(
                                "event_log.audit.page_summary",
                                state.items.len() as u64,
                                &[("page", page.as_str())],
                            )
                        })
                        .child(div().flex_1())
                        .child(self.audit_icon_button(
                            LucideIcon::ChevronLeft,
                            "event_log.audit.newer",
                            self.audit.loading || state.cursors.len() <= 1,
                            |this, _, _, cx| {
                                this.audit.recordings.cursors.pop();
                                this.refresh_audit_recordings(false, cx);
                            },
                            cx,
                        ))
                        .child(self.audit_icon_button(
                            LucideIcon::ChevronRight,
                            "event_log.audit.older",
                            self.audit.loading || state.next_cursor.is_none(),
                            |this, _, _, cx| {
                                this.audit
                                    .recordings
                                    .cursors
                                    .push(this.audit.recordings.next_cursor.clone());
                                this.refresh_audit_recordings(false, cx);
                            },
                            cx,
                        )),
                )
            })
            .into_any_element()
    }
}

fn duration_text(ms: i64) -> String {
    let seconds = ms.max(0) / 1000;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}
fn recording_state_key(state: RecordingState) -> &'static str {
    match state {
        RecordingState::InProgress => "event_log.recordings.active",
        RecordingState::Finished => "event_log.recordings.finished",
        RecordingState::Interrupted => "event_log.recordings.interrupted",
        RecordingState::Gaps => "event_log.recordings.partial",
        RecordingState::Expired => "event_log.recordings.expired",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxideterm_audit::{RecordingChunk, RecordingPage};
    use zeroize::Zeroizing;

    fn output(time: i64, value: &str) -> StoredRecordingFrame {
        StoredRecordingFrame {
            occurred_at_ms: time,
            kind: StoredRecordingFrameKind::Output(Zeroizing::new(value.as_bytes().to_vec())),
        }
    }

    #[test]
    fn pause_keeps_due_output_unapplied_but_seek_replays_it() {
        let mut pending = VecDeque::from([
            output(100, "first"),
            output(100, "second"),
            output(101, "later"),
        ]);
        assert!(due_recording_frames(&mut pending, 100, 0, None, false).is_empty());
        assert_eq!(pending.len(), 3);
        let seeking = due_recording_frames(&mut pending, 100, 0, Some(0), false);
        assert_eq!(seeking.len(), 2);
        assert!(
            matches!(&seeking[0].kind, StoredRecordingFrameKind::Output(bytes) if bytes.as_slice() == b"first")
        );
        assert!(
            matches!(&seeking[1].kind, StoredRecordingFrameKind::Output(bytes) if bytes.as_slice() == b"second")
        );
        assert_eq!(pending.front().unwrap().occurred_at_ms, 101);
    }

    #[test]
    fn active_tail_preserves_cursor_and_waits_for_more_chunks() {
        let mut page = RecordingPage {
            chunks: vec![RecordingChunk {
                sequence: 4,
                frames: vec![output(100, "visible")],
            }],
            expired_sequences: vec![5],
            next_cursor: None,
            state: RecordingState::InProgress,
            ended_at_ms: None,
        };
        assert_eq!(page_cursor(&page, Some(3)), Some(5));
        assert!(!recording_eof(&page));
        page.chunks.clear();
        page.expired_sequences.clear();
        assert_eq!(page_cursor(&page, Some(5)), Some(5));
        page.state = RecordingState::Finished;
        assert!(recording_eof(&page));
    }

    #[test]
    fn resize_burst_is_bounded_per_tick() {
        let mut pending = (0..300)
            .map(|_| StoredRecordingFrame {
                occurred_at_ms: 100,
                kind: StoredRecordingFrameKind::Resize {
                    columns: 80,
                    rows: 24,
                },
            })
            .collect();
        assert_eq!(
            due_recording_frames(&mut pending, 100, 0, None, true).len(),
            256
        );
        assert_eq!(pending.len(), 44);
    }
}
