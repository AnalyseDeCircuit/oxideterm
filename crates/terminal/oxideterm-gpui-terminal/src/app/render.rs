use std::{path::PathBuf, rc::Rc, sync::Arc, time::Instant};

use gpui::{
    Anchor, AnchoredPositionMode, AnyElement, App, BoxShadow, ClipboardItem, Context,
    ExternalPaths, FocusHandle, Focusable, FontWeight, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Render, SharedString, Window, anchored, div, point, prelude::*, px, relative,
    rgb, rgba,
};
use oxideterm_gpui_ui::button::{
    ButtonRadius, ContextChipOptions, IconButtonOptions, context_chip, icon_button,
};
use oxideterm_gpui_ui::confirm::{ConfirmDialogVariant, ConfirmDialogView, confirm_dialog};
use oxideterm_gpui_ui::context_menu::{
    clamp_context_menu_position, context_menu_action, context_menu_content,
    context_menu_event_boundary, context_menu_item_height_estimate, context_menu_item_with_icon,
    context_menu_item_with_icon_and_shortcut, context_menu_radio_item, context_menu_separator,
    context_menu_separator_height_estimate, context_menu_shortcut, context_menu_sub_content,
    place_context_submenu,
};
use oxideterm_gpui_ui::menu::menu_content;
use oxideterm_gpui_ui::modal::overlay_content_boundary;
use oxideterm_gpui_ui::progress::progress;
use oxideterm_gpui_ui::scroll::ScrollableElement;
use oxideterm_gpui_ui::separator::{SeparatorOrientation, separator};
use oxideterm_terminal::{
    BleConnectionStatus, DetectedModemProtocol, EncodingHint, KittyFileTransmissionControl,
    KittyFileTransmissionPrompt, ModemTransferDirection, SerialControlLine, SerialDisplayMode,
    SerialFlowControl, SerialLineEnding, SerialParity, SerialRuntimeOptions, SerialSendMode,
    SerialSessionConfig, TERMINAL_ENCODINGS, TermMode, TerminalCommandMark, TerminalCursorShape,
    TerminalEncoding, TerminalLifecycle, TerminalSessionKind, TerminalSnapshot, TmuxAction,
    TmuxUiState,
};

use super::{
    DropFallbackPrompt, ImageRenderCache, ModemProgressState, SmoothScrollSnapshotCache,
    TerminalBleStatus, TerminalCommandNavigationDirection, TerminalContextAction,
    TerminalContextMenu, TerminalContextSubmenu, TerminalPane, TerminalPaneEvent, TmuxPromptKind,
    TmuxPromptState, command_mark_ui_available, reconcile_snapshot_line_ids_from_sources,
};
use crate::background_cache::background_display_target;
use crate::terminal_ui::*;
use crate::terminal_view::*;
use oxideterm_gpui_terminal_view::surface::{
    TerminalPointer, TerminalSurface, TerminalSurfaceHost,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum CommandBlockCopy {
    Command,
    Output,
    CommandAndOutput,
}

#[derive(Clone, Copy)]
pub(super) enum CommandCopyFeedback {
    Copied,
    NoOutput,
    Failed,
}

// Bound stale frames under continuous output when the parser repeatedly wins the lock.
const MAX_SNAPSHOT_DEFER_DURATION: std::time::Duration = std::time::Duration::from_millis(32);

// Sibling renders are synchronous within one window update. Keep one blocking
// retry for secondary panes, without retaining any pane or a window registry.
fn claim_secondary_snapshot_retry(window: &Window, cx: &mut App) -> bool {
    thread_local! {
        static CLAIMED: std::cell::Cell<Option<gpui::WindowId>> = const { std::cell::Cell::new(None) };
    }
    let id = window.window_handle().window_id();
    if CLAIMED.replace(Some(id)) == Some(id) {
        return false;
    }
    cx.defer(move |_| {
        if CLAIMED.get() == Some(id) {
            CLAIMED.set(None);
        }
    });
    true
}

use oxideterm_gpui_terminal_view::context_menu::{
    self as terminal_menu, WIDTH as TERMINAL_CONTEXT_MENU_WIDTH,
};
const TERMINAL_CONTROL_ROW_HEIGHT: f32 = 34.0;
const SERIAL_CONTROL_BUTTON_RADIUS: f32 = 999.0;
// Keep diagnostic chrome away from the prompt and command text at the left edge.
const TERMINAL_HUD_TOP_RIGHT_INSET: f32 = 12.0;
const TERMINAL_AUTOSUGGEST_MAX_WIDTH: f32 = 440.0;

fn terminal_autosuggest_hints(labels: &TerminalAutosuggestLabels, macos: bool) -> (String, String) {
    let (select, run, remove) = if macos {
        ("⌥↑/↓", "Return", "⇧⌦")
    } else {
        ("Alt+↑/↓", "Enter", "Shift+Delete")
    };
    let select = labels.selection_shortcut.as_deref().unwrap_or(select);
    (
        labels
            .navigation_hint
            .replace("{{select}}", select)
            .replace("{{run}}", run),
        labels
            .dismiss_hint
            .replace("{{dismiss}}", "Esc")
            .replace("{{remove}}", remove),
    )
}

fn terminal_autosuggest_bounds(
    anchor: super::TerminalCursorAnchor,
    terminal_top: f32,
    desired_height: f32,
) -> Option<gpui::Bounds<gpui::Pixels>> {
    let margin = 8.0;
    let gap = 4.0;
    let width = (anchor.container_width - margin * 2.0).min(TERMINAL_AUTOSUGGEST_MAX_WIDTH);
    let below = (anchor.container_height - anchor.y - anchor.line_height - gap - margin).max(0.0);
    let above = (anchor.y - gap - margin).max(0.0);
    let use_below = below >= desired_height || below >= above;
    let height = desired_height.min(if use_below { below } else { above });
    if width <= 0.0 || height <= 0.0 {
        return None;
    }
    let left = anchor.x.clamp(
        margin,
        (anchor.container_width - width - margin).max(margin),
    );
    let top = terminal_top
        + if use_below {
            anchor.y + anchor.line_height + gap
        } else {
            anchor.y - gap - height
        };
    Some(gpui::Bounds::new(
        point(px(left), px(top)),
        gpui::size(px(width), px(height)),
    ))
}

fn terminal_autosuggest_highlight_ranges(
    command: &str,
    query: &str,
) -> Vec<std::ops::Range<usize>> {
    // GPUI highlights use UTF-8 byte offsets. Preserve the original character's
    // range when Unicode lowercasing expands it into multiple code points.
    let mut normalized = zeroize::Zeroizing::new(String::new());
    let mut source_ranges = Vec::new();
    for (start, ch) in command.char_indices() {
        for lower in ch.to_lowercase() {
            normalized.push(lower);
            source_ranges.push(start..start + ch.len_utf8());
        }
    }
    let query = zeroize::Zeroizing::new(query.to_lowercase());
    let matched: Vec<_> = if let Some(start) = normalized.find(query.as_str()) {
        let first = normalized[..start].chars().count();
        source_ranges
            .iter()
            .skip(first)
            .take(query.chars().count())
            .cloned()
            .collect()
    } else {
        let mut remaining = query.chars().peekable();
        let subseq: Vec<_> = normalized
            .chars()
            .zip(&source_ranges)
            .filter_map(|(ch, range)| {
                if remaining.peek() == Some(&ch) {
                    remaining.next();
                    Some(range.clone())
                } else {
                    None
                }
            })
            .collect();
        if remaining.peek().is_some() {
            Vec::new()
        } else {
            subseq
        }
    };
    let mut ranges: Vec<std::ops::Range<usize>> = Vec::new();
    for range in matched {
        if let Some(last) = ranges.last_mut()
            && range.start <= last.end
        {
            last.end = last.end.max(range.end);
        } else {
            ranges.push(range);
        }
    }
    ranges
}

fn quote_posix_shell_word(value: &str) -> String {
    let mut quoted = String::with_capacity(value.len() + 2);
    quoted.push('\'');
    for character in value.chars() {
        if character == '\'' {
            // Re-enter single quotes after emitting one literal quote outside them.
            quoted.push_str("'\\''");
        } else {
            quoted.push(character);
        }
    }
    quoted.push('\'');
    quoted
}

fn external_paths_for_local_terminal(paths: &[PathBuf]) -> Option<String> {
    if paths.is_empty() {
        return None;
    }

    let mut input = String::new();
    for (index, path) in paths.iter().enumerate() {
        // Refuse lossy conversion because inserting a different path is worse than ignoring it.
        let path = path.to_str()?;
        if index > 0 {
            input.push(' ');
        }
        input.push_str(&quote_posix_shell_word(path));
    }
    input.push(' ');
    Some(input)
}

fn terminal_pane_base_is_transparent(has_window_background: bool) -> bool {
    // Content-scoped images paint inside the pane above its fallback color.
    // A window-scoped image always needs a transparent pane base, including
    // visual-bell frames, so ordinary shell BEL events cannot hide the image.
    has_window_background
}

pub(super) fn terminal_visual_bell_duration_ms(style: TerminalBellStyle) -> u64 {
    match style {
        TerminalBellStyle::Off => 0,
        TerminalBellStyle::SoftFlash => 260,
        TerminalBellStyle::EdgeGlow => 320,
        TerminalBellStyle::CursorPulse => 360,
        TerminalBellStyle::HeaderStrip => 320,
    }
}

fn terminal_visual_bell_soft_flash_color(bell_accent: u32, progress: f32, is_light: bool) -> u32 {
    // Immediate attack with smooth exponential-like decay so BEL registers on
    // frame 1 without flooding the canvas or washing out terminal text.
    let fade = (1.0 - progress.clamp(0.0, 1.0)).powf(1.8);
    let max_alpha = if is_light { 24.0 } else { 30.0 };
    let alpha = (fade * max_alpha).round().clamp(0.0, 255.0) as u8;
    serial_color_alpha(bell_accent, alpha)
}

fn terminal_visual_bell_core_hex(bell_accent: u32, is_light: bool) -> u32 {
    if is_light {
        bell_accent
    } else {
        // Lift the beam core gently toward white on dark surfaces for a crisp specular glint.
        let r = (((bell_accent >> 16) & 0xff) + 0xff) / 2;
        let g = (((bell_accent >> 8) & 0xff) + 0xff) / 2;
        let b = ((bell_accent & 0xff) + 0xff) / 2;
        (r << 16) | (g << 8) | b
    }
}

fn terminal_cursor_shape_for_render(
    terminal_shape: TerminalCursorShape,
    preferred_shape: TerminalCursorShape,
) -> TerminalCursorShape {
    // Full-screen applications place the cursor in arbitrary scratch cells before hiding it.
    // Preserve that protocol state while still applying the user's shape to visible cursors.
    if terminal_shape == TerminalCursorShape::Hidden {
        TerminalCursorShape::Hidden
    } else {
        preferred_shape
    }
}

impl Focusable for TerminalPane {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

fn cursor_trail_active(focus: &FocusHandle, window: &Window, cx: &App) -> bool {
    focus.is_focused(window)
        && window.is_visible()
        && window.is_window_active()
        && !cx.reduce_motion()
}

impl TerminalSurfaceHost for TerminalPane {
    fn reports_physical_modifiers(&self) -> bool {
        self.marked_text.is_none()
            && self.tmux_prompt.is_none()
            && !self.modem_transfer_active()
            && self.terminal.lock().mode().intersects(
                oxideterm_terminal::TermMode::REPORT_ALL_KEYS_AS_ESC
                    | oxideterm_terminal::TermMode::WIN32_INPUT,
            )
    }
    fn pointer_event(
        &mut self,
        event: TerminalPointer<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            TerminalPointer::Down(event) => {
                self.handle_mouse_down(event, cx);
                if event.button == MouseButton::Right
                    && self.tracked_right_application_modifiers.is_none()
                {
                    window.prevent_default();
                }
            }
            TerminalPointer::Move(event) => self.handle_mouse_move(event, cx),
            TerminalPointer::Leave => {
                self.clear_terminal_hover(cx);
                self.set_scrollbar_hovered(false, cx);
            }
            TerminalPointer::Up(event) => self.handle_mouse_up(event, cx),
            TerminalPointer::UpOutside(event) => self.handle_mouse_up_out(event, cx),
            TerminalPointer::Scroll(event) => self.handle_scroll(event, cx),
        }
    }
    fn terminal_key_down(
        &mut self,
        event: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.handle_surface_key(event, Some(window), cx)
    }
    fn terminal_key_up(
        &mut self,
        event: &gpui::KeyUpEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.handle_key_up(event, cx);
    }
}

// Display data only. Commands, input and permission checks still use the live session.
#[derive(Default)]
pub(super) struct RenderTransport {
    pub(super) tmux: Option<std::sync::Arc<TmuxUiState>>,
    serial: Option<Box<super::TerminalSerialStatus>>,
    ble: Option<Box<super::TerminalBleStatus>>,
    et_reconnecting: bool,
}

impl TerminalPane {
    pub(super) fn try_render_session(
        &self,
    ) -> Option<parking_lot::MutexGuard<'_, super::TerminalSession>> {
        let session = self.terminal.try_lock();
        if session.is_none() {
            self.render_retry.set(true);
        }
        session
    }
}

impl Render for TerminalPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.bind_host_window(window, cx);
        let current_scale_bits = window.scale_factor().to_bits();
        if self.metrics_dirty || self.metrics_scale_factor_bits != current_scale_bits {
            self.metrics = TerminalMetrics::measure_with_preferences(window, &self.preferences);
            self.metrics_scale_factor_bits = current_scale_bits;
            self.metrics_dirty = false;
        }
        let owner = self.terminal.clone();
        let session = owner.try_lock();
        self.render_retry.set(session.is_none());
        if let Some(session) = session.as_deref() {
            self.render_transport = RenderTransport {
                tmux: session.tmux_state(),
                serial: self.serial_status_for(session).map(Box::new),
                ble: self.ble_status_for(session).map(Box::new),
                et_reconnecting: self.session_kind() == TerminalSessionKind::Et
                    && session.et_status().is_some_and(|status| {
                        status.connection == oxideterm_terminal::EtConnectionStatus::Reconnecting
                    }),
            };
        }
        if self.snapshot_dirty && self.is_presented() {
            // Hidden panes keep their emulator state current without copying the full grid. The
            // first visible render after activation materializes exactly one latest snapshot.
            let snapshot_started = Instant::now();
            #[cfg(feature = "bench")]
            let backend_snapshot_started = Instant::now();
            let wait = self
                .snapshot_deferred_since
                .map_or(std::time::Duration::ZERO, |since| {
                    snapshot_started.duration_since(since)
                });
            let next = session.and_then(|terminal| {
                terminal
                    .try_replace_render_snapshot(&mut self.snapshot, true)
                    .or_else(|| {
                        // Never spend the shared retry on an uncontended lock. The focused
                        // pane keeps its deadline; a late sibling cannot starve indefinitely.
                        if wait >= MAX_SNAPSHOT_DEFER_DURATION
                            && self.is_presented()
                            && ((self.focused && self.window_active)
                                || wait >= MAX_SNAPSHOT_DEFER_DURATION * 2
                                || claim_secondary_snapshot_retry(window, cx))
                        {
                            terminal.try_replace_render_snapshot(&mut self.snapshot, false)
                        } else {
                            None
                        }
                    })
            });
            #[cfg(feature = "bench")]
            {
                self.benchmark_backend_snapshot_micros = backend_snapshot_started
                    .elapsed()
                    .as_micros()
                    .min(u128::from(u64::MAX))
                    as u64;
            }
            if let Some((snapshot, selection, mode)) = next {
                self.render_mode = mode;
                if snapshot.display_offset == 0 {
                    self.clear_smooth_scroll_remainder();
                }
                #[cfg(feature = "bench")]
                let snapshot_state_started = Instant::now();
                if !snapshot.shares_content_with(&self.snapshot) {
                    self.mark_terminal_content_changed(cx);
                }
                self.snapshot = self.stamp_snapshot_with_selection(snapshot, selection);
                self.recover_terminal_autosuggest_input();
                #[cfg(feature = "bench")]
                {
                    self.benchmark_snapshot_state_micros = snapshot_state_started
                        .elapsed()
                        .as_micros()
                        .min(u128::from(u64::MAX))
                        as u64;
                }
                self.snapshot_dirty = false;
                self.render_stats.snapshot_micros = snapshot_started
                    .elapsed()
                    .as_micros()
                    .min(u128::from(u64::MAX))
                    as u64;
            } else {
                // The final wakeup may already have been drained. Keep damage pending and
                // retry next frame even if the producer stops before releasing the lock.
                self.snapshot_deferred_since.get_or_insert(snapshot_started);
            }
        } else {
            drop(session);
        }
        if self.preferences.show_performance_overlay {
            // Arbitrary background output is not an echo. Measure only the frame
            // boundary here; the isolated PTY probe verifies actual reply tokens.
            let input = self.last_terminal_input;
            if self.last_latency_sampled_input != Some(input) {
                self.last_latency_sampled_input = Some(input);
                let pane = cx.entity().downgrade();
                window.on_next_frame(move |_, cx| {
                    let elapsed = input.elapsed().as_micros().min(u128::from(u64::MAX)) as u64;
                    let _ = pane.update(cx, |pane, cx| {
                        if !pane.preferences.show_performance_overlay {
                            return;
                        }
                        let samples = &mut pane.input_latency_samples_micros;
                        if samples.len() == super::TERMINAL_PERFORMANCE_SAMPLE_CAPACITY {
                            samples.pop_front();
                        }
                        samples.push_back(elapsed);
                        let (p50, p95, p99) = super::terminal_latency_percentiles(samples);
                        pane.render_stats.input_latency_p50_micros = p50;
                        pane.render_stats.input_latency_p95_micros = p95;
                        pane.render_stats.input_latency_p99_micros = p99;
                        cx.notify();
                    });
                });
            }
            // Element timings are published after prepaint and paint, so the pane displays the
            // most recently completed frame without scheduling an extra diagnostic repaint.
            let performance = self.layout_cache.borrow().performance();
            self.render_stats.layout_micros = performance.layout_micros;
            self.render_stats.paint_micros = performance.paint_micros;
            self.render_stats.layout_cache_hit_percent = performance.cache_hit_percent;
        }
        if self
            .interactive_trigger_hover
            .as_ref()
            .is_some_and(|hover| hover.generation != self.snapshot_generation)
            || self
                .timestamp_hover
                .as_ref()
                .is_some_and(|hover| hover.generation != self.snapshot_generation)
        {
            self.clear_terminal_hover(cx);
        }
        if self
            .archive_hover
            .as_ref()
            .is_some_and(|hover| hover.generation != self.snapshot_generation)
        {
            self.clear_terminal_hover(cx);
        }
        if self.mark_window.inference.retry {
            self.refresh_inference(self.render_mode);
            if self.mark_window.inference.retry {
                self.render_retry.set(true);
            }
        }
        self.refresh_command_folding();
        if self.pending_search_reveal == Some(super::SearchReveal::Selected)
            && !self.command_folding.deferred
            && !self.command_grid_pending()
            && self.search_task.is_none()
            && self.search_cache.is_some()
        {
            self.pending_search_reveal = None;
            self.scroll_to_selected_search_match(cx);
        }
        self.refresh_long_line_view();
        let now = Instant::now();
        let _ = self.advance_smooth_scroll_animation(now);
        let fold_animating = self.advance_command_fold_animations(now);
        let theme_transition_colors = self.advance_theme_transition(now);
        let dilation_settle_row = self
            .theme_dilation_settle_row
            .filter(|_| theme_transition_colors.is_none());
        let scrollbar_display_offset = self.smooth_scroll_display_offset();
        if self.context_menu.as_ref().is_some_and(|menu| {
            menu.trigger
                .as_ref()
                .is_some_and(|trigger| trigger.generation != self.snapshot_generation)
                || (menu.command_copy
                    && self
                        .command_copy_target(menu.command_mark_id.as_deref())
                        .is_none())
        }) {
            self.dismiss_terminal_context_menu(cx);
        }
        let (mut snapshot, smooth_scroll_y_offset, viewport_rows) =
            self.render_snapshot_for_smooth_scroll();
        if !self.command_folding.deferred {
            self.refresh_visible_command_marks(&snapshot);
        }
        if let Some((id, part)) = self.mark_window.pending_copy.take() {
            self.copy_command_block(&id, part, true, cx);
        } else if self.mark_window.copy_feedback.is_some()
            && self
                .command_copy_target(self.selected_command_mark_id.as_deref())
                .is_none()
        {
            self.mark_window.copy_feedback = None;
        }
        if let Some(settled) = dilation_settle_row {
            let next = settled.saturating_add(super::THEME_DILATION_SETTLE_ROWS_PER_FRAME);
            self.theme_dilation_settle_row = (next < viewport_rows).then_some(next);
        }
        let bell_duration_ms =
            terminal_visual_bell_duration_ms(self.preferences.effective_bell_style());
        let bell_progress = if bell_duration_ms == 0 {
            None
        } else {
            self.bell_flash_started_at.and_then(|started| {
                let elapsed_secs = now.saturating_duration_since(started).as_secs_f32();
                let progress = elapsed_secs / (bell_duration_ms as f32 / 1000.0);
                (progress < 1.0).then_some(progress.clamp(0.0, 1.0))
            })
        };
        if self.is_presented()
            && (self.snapshot_dirty
                || self.smooth_scroll_animation.is_some()
                || fold_animating
                || theme_transition_colors.is_some()
                || self.theme_dilation_settle_row.is_some()
                || bell_progress.is_some())
        {
            window.request_animation_frame();
        }
        snapshot.cursor_shape =
            terminal_cursor_shape_for_render(snapshot.cursor_shape, self.preferences.cursor_shape);
        // Mode belongs to the displayed grid; re-reading it would wait for the parser again.
        let terminal_mode = self.render_mode;
        let tmux_state = self.render_transport.tmux.clone();
        let tmux_message = tmux_state.as_ref().and_then(|state| {
            (state.message_generation > self.dismissed_tmux_message_generation)
                .then(|| {
                    state
                        .message
                        .clone()
                        .map(|message| (state.message_generation, message))
                })
                .flatten()
        });
        let terminal_top =
            if tmux_state.is_some() || self.is_serial_transport() || self.is_ble_transport() {
                self.terminal_control_bar_height()
            } else {
                0.0
            };
        let decode_images = self
            .preferences
            .render_policy
            .terminal_graphics
            .decode_images;
        self.image_cache
            .set_animation_enabled(self.preferences.render_policy.allow_animations);
        let image_requests = self
            .image_cache
            .take_preparation_requests(&snapshot.images, decode_images);
        if !image_requests.is_empty() {
            let generation = self.image_cache.generation;
            let keys: Vec<_> = image_requests.iter().map(|r| r.key).collect();
            let preparation_task = cx.background_executor().spawn(async move {
                let started = Instant::now();
                let prepared = image_requests
                    .into_iter()
                    .filter_map(ImageRenderCache::prepare_snapshot)
                    .collect();
                (prepared, started.elapsed())
            });
            cx.spawn(async move |weak, cx| {
                let (prepared, elapsed) = preparation_task.await;
                let _ = weak.update(cx, |this, cx| {
                    if generation != this.image_cache.generation {
                        return;
                    }
                    this.image_cache.finish_preparations(&keys, prepared);
                    this.memory_stats_dirty = true;
                    this.render_stats.image_prepare_micros =
                        elapsed.as_micros().min(u128::from(u64::MAX)) as u64;
                    cx.notify();
                });
            })
            .detach();
        }
        let waiting = self
            .image_cache
            .waiting_bytes()
            .filter(|_| self.is_presented());
        if self.image_cache.retry.as_ref().map(|(bytes, _)| *bytes) != waiting {
            self.image_cache.retry = waiting.map(|bytes| {
                let task = cx.spawn(async move |weak, cx| {
                    oxideterm_background_media::wait_for_image_bytes(bytes).await;
                    let _ = weak.update(cx, |this, cx| {
                        this.image_cache.retry_uploads(bytes);
                        if this.is_presented() {
                            cx.notify();
                        }
                    });
                });
                (bytes, task)
            });
        }
        let rendered_images = self
            .image_cache
            .cached_images(&snapshot.images, decode_images);
        self.drop_retired_images(window, cx);
        if self.preferences.show_performance_overlay {
            // Sample after folded/smooth-scroll snapshots and image cache retirements settle.
            self.refresh_terminal_memory_stats_if_due(now, self.render_stats.memory_bytes == 0);
        }
        let row_timestamps = self.terminal_timestamps_enabled.then(|| {
            let signature = snapshot.lines.layout_signature(0..snapshot.lines.len());
            if let Some((previous, store)) = &self.visible_timestamps
                && *previous == signature
            {
                return Arc::clone(store);
            }
            let store = Arc::new(self.row_timestamps.for_rows(&snapshot.lines));
            self.visible_timestamps = Some((signature, store.clone()));
            store
        });
        let search_matches = self.current_search_matches();
        let display_hits = if self.long_line_view_active() {
            self.long_line_view
                .display_hits(&search_matches, self.selected_search_match)
        } else {
            self.folded_search_hits(&search_matches, &snapshot)
        };
        let selection_highlight_query = self.selection_highlight_query();

        let background = self.preferences.background.clone().filter(|_background| {
            // Keep terminal repaint frames off the filesystem hot path; image
            // fallback and the background loader handle missing files.
            self.preferences.render_policy.allow_background_images
        });
        let background_display = self
            .bounds
            .map(|bounds| background_display_target(bounds.size, window.scale_factor()))
            .unwrap_or_else(|| {
                // The viewport bounds are only known after the first layout pass,
                // so fall back to the window content area.
                background_display_target(window.bounds().size, window.scale_factor())
            });
        let background_layer = background.as_ref().map(|background| {
            terminal_background_layer(
                background.clone(),
                if oxideterm_gpui_background::is_streaming_source(&background.path) {
                    None
                } else {
                    self.background_image_cache
                        .render_background_image(background, background_display)
                },
                window,
                cx,
            )
        });
        if let Some(ready) = self.background_image_cache.take_completion() {
            self.background_image_completion = Some(cx.spawn(async move |weak, cx| {
                ready.await;
                let _ = weak.update(cx, |pane, cx| {
                    pane.background_image_completion = None;
                    if pane.background_image_cache.drain_completed() && pane.is_presented() {
                        cx.notify();
                    }
                });
            }));
        }
        let transparent_pane_base =
            terminal_pane_base_is_transparent(self.preferences.transparent_background);
        // A wallpaper needs its own scrim. Without one, tint the pane itself
        // with the terminal palette, independently of the application theme.
        let has_wallpaper = transparent_pane_base || background_layer.is_some();
        let glass_base =
            self.native_backdrop && self.preferences.workbench_canvas_tint && !has_wallpaper;
        let background_scrim = has_wallpaper.then(|| {
            // Keep terminal imagery behind the same uniform canvas tint used by
            // non-terminal tabs and sidebars so bright backgrounds never expose raw pixels.
            let alpha = (self
                .theme
                .tokens
                .metrics
                .sidebar_vibrancy_alpha
                .clamp(0.0, 1.0)
                * 255.0)
                .round() as u32;
            div()
                .absolute()
                .inset_0()
                .bg(rgba((self.theme.background << 8) | alpha))
        });
        let bell_style = self.preferences.effective_bell_style();
        let bell_accent = self.theme.tokens.ui.accent;
        let bell_light = self.theme.tokens.ui.is_light();
        let bell_modern = self.theme.tokens.is_modern_shell();
        let bell_overlay_layer = bell_progress.and_then(|progress| match bell_style {
            TerminalBellStyle::SoftFlash => {
                let ease_out = 1.0 - (1.0 - progress).powi(3);
                let fade = (1.0 - progress).powf(1.8);
                let halo_alpha = (fade * if bell_light { 72.0 } else { 96.0 })
                    .round()
                    .clamp(0.0, 255.0) as u8;
                let rim_alpha = (fade * if bell_light { 58.0 } else { 78.0 })
                    .round()
                    .clamp(0.0, 255.0) as u8;
                Some(
                    // Paint a soft ambient breath + diffused inner vignette halo
                    // instead of a harsh flat full-screen rectangle.
                    div()
                        .absolute()
                        .inset_0()
                        .bg(rgba(terminal_visual_bell_soft_flash_color(
                            bell_accent,
                            progress,
                            bell_light,
                        )))
                        .shadow(vec![BoxShadow {
                            color: rgba(serial_color_alpha(bell_accent, halo_alpha)).into(),
                            offset: point(px(0.0), px(0.0)),
                            blur_radius: px(32.0 + 24.0 * ease_out),
                            spread_radius: px(4.0),
                            inset: true,
                        }])
                        .child(
                            div()
                                .absolute()
                                .top(px(terminal_top))
                                .left_0()
                                .right_0()
                                .h(px(1.0))
                                .bg(rgba(serial_color_alpha(bell_accent, rim_alpha))),
                        ),
                )
            }
            TerminalBellStyle::EdgeGlow => {
                let ease_out = 1.0 - (1.0 - progress).powi(3);
                let decay = (1.0 - progress).powf(1.7);
                let border_alpha = (decay * if bell_light { 165.0 } else { 190.0 })
                    .round()
                    .clamp(0.0, 255.0) as u8;
                let inner_rim_alpha = (decay * if bell_light { 96.0 } else { 126.0 })
                    .round()
                    .clamp(0.0, 255.0) as u8;
                let outer_bloom_alpha = (decay * if bell_light { 54.0 } else { 76.0 })
                    .round()
                    .clamp(0.0, 255.0) as u8;
                let edge_radius = if bell_modern {
                    oxideterm_gpui_ui::surface::modern_workspace_sheet_radius(&self.theme.tokens)
                        .min(12.0)
                } else {
                    0.0
                };
                Some(
                    div()
                        .absolute()
                        .inset_0()
                        .when(edge_radius > 0.0, |el| el.rounded(px(edge_radius)))
                        .border_1()
                        .border_color(rgba(serial_color_alpha(bell_accent, border_alpha)))
                        .shadow(vec![
                            BoxShadow {
                                color: rgba(serial_color_alpha(bell_accent, inner_rim_alpha))
                                    .into(),
                                offset: point(px(0.0), px(0.0)),
                                blur_radius: px(10.0 + 10.0 * ease_out),
                                spread_radius: px(1.0),
                                inset: true,
                            },
                            BoxShadow {
                                color: rgba(serial_color_alpha(bell_accent, outer_bloom_alpha))
                                    .into(),
                                offset: point(px(0.0), px(0.0)),
                                blur_radius: px(28.0 + 20.0 * ease_out),
                                spread_radius: px(4.0),
                                inset: true,
                            },
                        ]),
                )
            }
            TerminalBellStyle::HeaderStrip => {
                let ease_out = 1.0 - (1.0 - progress).powi(3);
                let span = (0.14 + 0.86 * ease_out).min(1.0);
                let core_span = (span * 0.42).min(0.46);
                let fade = (1.0 - progress).powf(1.55);
                let bar_alpha = (fade * if bell_light { 215.0 } else { 235.0 })
                    .round()
                    .clamp(0.0, 255.0) as u8;
                let core_alpha = (fade * if bell_light { 190.0 } else { 245.0 })
                    .round()
                    .clamp(0.0, 255.0) as u8;
                let glow_alpha = (fade * if bell_light { 96.0 } else { 136.0 })
                    .round()
                    .clamp(0.0, 255.0) as u8;
                let core_hex = terminal_visual_bell_core_hex(bell_accent, bell_light);
                Some(
                    div()
                        .absolute()
                        .top(px(terminal_top))
                        .left_0()
                        .right_0()
                        .h(px(16.0))
                        .child(
                            div()
                                .absolute()
                                .top_0()
                                .left(relative((0.5 - span * 0.5).max(0.0)))
                                .w(relative(span))
                                .h(px(2.0))
                                .rounded_full()
                                .bg(rgba(serial_color_alpha(bell_accent, bar_alpha)))
                                .shadow(vec![
                                    BoxShadow {
                                        color: rgba(serial_color_alpha(bell_accent, glow_alpha))
                                            .into(),
                                        offset: point(px(0.0), px(2.0)),
                                        blur_radius: px(10.0),
                                        spread_radius: px(1.0),
                                        inset: false,
                                    },
                                    BoxShadow {
                                        color: rgba(serial_color_alpha(
                                            bell_accent,
                                            glow_alpha / 2,
                                        ))
                                        .into(),
                                        offset: point(px(0.0), px(5.0)),
                                        blur_radius: px(20.0),
                                        spread_radius: px(2.0),
                                        inset: false,
                                    },
                                ]),
                        )
                        .child(
                            div()
                                .absolute()
                                .top_0()
                                .left(relative((0.5 - core_span * 0.5).max(0.0)))
                                .w(relative(core_span))
                                .h(px(1.5))
                                .rounded_full()
                                .bg(rgba(serial_color_alpha(core_hex, core_alpha))),
                        ),
                )
            }
            _ => None,
        });
        let autosuggest_overlay = {
            let candidates = self.popup_candidates(cx);
            (!candidates.is_empty())
                .then(|| self.render_terminal_autosuggest_overlay(candidates, terminal_top, cx))
        };
        let cursor_cell = std::cell::LazyCell::new(|| {
            snapshot
                .lines
                .get(snapshot.cursor_row)
                .map(|row| {
                    self.layout_cache.borrow_mut().visual_cursor_cell(
                        row,
                        snapshot.cursor_col,
                        self.settings.bidi_enabled,
                    )
                })
                .unwrap_or((snapshot.cursor_col, 1))
        });
        let cursor_bell_layer = bell_progress.and_then(|progress| {
            (bell_style == TerminalBellStyle::CursorPulse).then(|| {
                let ease_out = 1.0 - (1.0 - progress).powi(3);
                let primary_d = 14.0 + 52.0 * ease_out;
                let primary_r = primary_d * 0.5;
                let primary_fade = (1.0 - progress).powf(1.85);
                let ring_alpha = (primary_fade * if bell_light { 195.0 } else { 220.0 })
                    .round()
                    .clamp(0.0, 255.0) as u8;
                let glow_alpha = (primary_fade * if bell_light { 88.0 } else { 128.0 })
                    .round()
                    .clamp(0.0, 255.0) as u8;
                let core_fade = (1.0 - (progress * 2.1).min(1.0)).powi(2);
                let core_alpha = (core_fade * if bell_light { 115.0 } else { 150.0 })
                    .round()
                    .clamp(0.0, 255.0) as u8;
                let echo = (progress > 0.18).then(|| {
                    let echo_p = ((progress - 0.18) / 0.82).clamp(0.0, 1.0);
                    let echo_ease = 1.0 - (1.0 - echo_p).powi(3);
                    let echo_d = 10.0 + 38.0 * echo_ease;
                    let echo_fade = (1.0 - echo_p).powf(1.8);
                    let echo_alpha = (echo_fade * if bell_light { 130.0 } else { 155.0 })
                        .round()
                        .clamp(0.0, 255.0) as u8;
                    (echo_d, echo_alpha)
                });
                let (center_x, center_y) = if snapshot.display_offset == 0
                    && snapshot.cursor_row < viewport_rows
                    && snapshot.cursor_shape != TerminalCursorShape::Hidden
                {
                    let (visual_col, cell_span) = *cursor_cell;
                    let cell_w = f32::from(self.metrics.cell_width);
                    let line_h = self.metrics.line_height_f32();
                    let text_left =
                        self.timestamp_gutter_width() + self.command_mark_gutter_width();
                    (
                        text_left + (visual_col as f32 + cell_span as f32 * 0.5) * cell_w
                            - f32::from(self.pinned_horizontal_offset()),
                        (snapshot.cursor_row as f32 + 0.5) * line_h
                            + f32::from(smooth_scroll_y_offset),
                    )
                } else if let Some(bounds) = self.bounds {
                    (
                        f32::from(bounds.size.width) * 0.5,
                        f32::from(bounds.size.height) * 0.5,
                    )
                } else {
                    (120.0, 80.0)
                };
                div()
                    .absolute()
                    .inset_0()
                    .child(
                        div()
                            .absolute()
                            .left(px(center_x - primary_r))
                            .top(px(center_y - primary_r))
                            .size(px(primary_d))
                            .rounded_full()
                            .border_1()
                            .border_color(rgba(serial_color_alpha(bell_accent, ring_alpha)))
                            .shadow(vec![BoxShadow {
                                color: rgba(serial_color_alpha(bell_accent, glow_alpha)).into(),
                                offset: point(px(0.0), px(0.0)),
                                blur_radius: px(12.0),
                                spread_radius: px(1.0),
                                inset: false,
                            }]),
                    )
                    .when_some(echo, |layer, (echo_d, echo_alpha)| {
                        let echo_r = echo_d * 0.5;
                        layer.child(
                            div()
                                .absolute()
                                .left(px(center_x - echo_r))
                                .top(px(center_y - echo_r))
                                .size(px(echo_d))
                                .rounded_full()
                                .border_1()
                                .border_color(rgba(serial_color_alpha(bell_accent, echo_alpha))),
                        )
                    })
                    .when(core_alpha > 0, |layer| {
                        let core_d = 10.0;
                        let core_r = core_d * 0.5;
                        layer.child(
                            div()
                                .absolute()
                                .left(px(center_x - core_r))
                                .top(px(center_y - core_r))
                                .size(px(core_d))
                                .rounded_full()
                                .bg(rgba(serial_color_alpha(bell_accent, core_alpha)))
                                .shadow(vec![BoxShadow {
                                    color: rgba(serial_color_alpha(bell_accent, core_alpha)).into(),
                                    offset: point(px(0.0), px(0.0)),
                                    blur_radius: px(10.0),
                                    spread_radius: px(1.0),
                                    inset: false,
                                }]),
                        )
                    })
            })
        });
        // Keep the guides from the displayed frame. Hit testing stays gated
        // on the live command coordinates being ready.
        let show_annotations =
            self.command_folding.deferred || self.command_actions_available(terminal_mode);
        let command_mark_ui_visible =
            command_mark_ui_available(self.settings.command_marks_enabled, terminal_mode)
                && show_annotations;
        let selected_command_mark_id = if show_annotations {
            self.selected_command_mark_id.clone()
        } else {
            None
        };
        let hovered_command_mark_id = if show_annotations {
            self.hovered_command_mark_id.clone()
        } else {
            None
        };
        let performance_metrics_enabled = self.preferences.show_performance_overlay;
        #[cfg(feature = "bench")]
        let performance_metrics_enabled =
            performance_metrics_enabled || self.benchmark_performance_metrics_enabled;
        let scrollbar_active = self.scrollbar_hovered || self.scrollbar_drag.is_some();
        let scrollbar_animated = self.theme.tokens.motion.enabled && !cx.reduce_motion();
        let (scrollbar_opacity, scrollbar_emphasis, scrollbar_animating) =
            self.scrollbar_motion.advance(
                self.scrollbar_visible,
                scrollbar_active,
                &self.theme.tokens,
                now,
                scrollbar_animated,
            );
        if scrollbar_animating {
            window.request_animation_frame();
        }
        let cursor_trail_allowed = self.preferences.cursor_trail.enabled
            && self.preferences.cursor_trail.opacity > 0.001
            && self.preferences.render_policy.allow_animations
            && self.theme.tokens.motion.enabled
            && cursor_trail_active(&self.focus_handle, window, cx);
        let cursor_trail_input = (cursor_trail_allowed
            && snapshot.display_offset == 0
            && snapshot.cursor_shape != TerminalCursorShape::Hidden
            && snapshot.cursor_row < viewport_rows
            && snapshot.cursor_col < snapshot.cols
            && self.marked_text.is_none()
            && smooth_scroll_y_offset == px(0.0))
        .then(|| {
            let (visual_col, cell_span) = *cursor_cell;
            let cell_width = self.metrics.cell_width_f32();
            let line_height = self.metrics.line_height_f32();
            crate::cursor_trail::CursorTrailFrameInput {
                viewport: crate::cursor_trail::CursorTrailViewportKey {
                    cols: snapshot.cols,
                    rows: viewport_rows,
                    cell_width_bits: cell_width.to_bits(),
                    line_height_bits: line_height.to_bits(),
                    alt_screen: terminal_mode.contains(TermMode::ALT_SCREEN),
                    scale_factor_bits: window.scale_factor().to_bits(),
                },
                visual_col,
                row: snapshot.cursor_row,
                cell_span,
                shape: snapshot.cursor_shape,
                cell_width,
                line_height,
            }
        });
        let cursor_trail = self.cursor_trail.borrow_mut().advance(
            cursor_trail_input,
            &self.preferences.cursor_trail,
            self.theme.header_foreground,
            now,
        );
        let cursor_layer = self.should_blink_cursor(terminal_mode).then(|| {
            self.cursor_layer
                .get_or_insert_with(|| gpui::PaintVisibility::new(window, self.cursor_visible))
                .clone()
        });
        let logical = self.logical_viewport();
        // Logical rows already count from the oldest retained physical row.
        // Folded rows still use grid coordinates, even when fetched from history.
        let line_number_origin = if logical.is_some() {
            Some(0)
        } else {
            self.command_folding.line_number_origin()
        };
        let terminal_element = TerminalElement::new_with_images_and_bidi(
            snapshot,
            rendered_images,
            self.displayed_selection().filter(|s| !s.is_empty()),
            self.metrics.clone(),
            self.theme.clone(),
            self.cursor_visible || cursor_layer.is_none(),
            None,
            self.search_query.clone(),
            search_matches,
            self.selected_search_match,
            self.hovered_link.clone(),
            self.settings.bidi_enabled,
            Some(TerminalElementInput {
                focus_handle: self.focus_handle.clone(),
                view: cx.entity(),
                // A gutter toggle, precision change or extra line-number digit can
                // change the available PTY columns without moving the pane.
                last_viewport_bounds: self
                    .bounds
                    .filter(|_| self.viewport_gutter_cells == self.gutter_cells()),
                last_viewport_scale_factor_bits: self.viewport_scale_factor_bits,
            }),
        )
        .cursor_layer(cursor_layer)
        .preedit(self.marked_text.clone())
        .marked_text_caret(self.marked_text_caret_utf16)
        .theme_transition_colors(theme_transition_colors)
        .dilation_settle_row(dilation_settle_row)
        .privacy_peek_cell(self.hovered_privacy_cell)
        .detect_file_paths_as_links(self.settings.detect_file_paths_as_links)
        .precomputed_search_matches()
        .selection_highlight_query(selection_highlight_query)
        .command_annotations(
            if show_annotations {
                self.command_marks_render_cache.clone()
            } else {
                Arc::from([])
            },
            selected_command_mark_id,
            hovered_command_mark_id,
        )
        .command_folding(
            self.command_folding.active.clone(),
            command_mark_ui_visible,
            self.command_fold_marker_rotations(now),
        )
        .layout_cache(self.layout_cache.clone())
        .highlight_rules(self.preferences.highlight_rules.clone())
        .transient_command_highlight(
            self.command_context_highlighting_enabled
                .then(|| self.command_fact_ledger.transient_command_highlight())
                .flatten()
                .map(|mut highlight| {
                    highlight.output_start_global_line =
                        self.mark_display_line(highlight.output_start_global_line);
                    highlight.output_end_global_line = highlight
                        .output_end_global_line
                        .map(|line| self.mark_display_line(line));
                    highlight
                }),
        )
        .when(
            self.semantic_coloring_enabled() && !terminal_mode.contains(TermMode::ALT_SCREEN),
            |element| {
                element.semantic_configuration(
                    true,
                    self.preferences.semantic_scheme.resolve(),
                    self.preferences.semantic_shell,
                )
            },
        )
        .row_timestamps(row_timestamps)
        .timestamp_precision(self.preferences.timestamp_precision)
        .line_numbers_enabled(self.terminal_line_numbers_enabled)
        .line_number_origin(line_number_origin)
        .gutter_buffer_lines(self.gutter_buffer_lines())
        .transparent_background(has_wallpaper || glass_base)
        .ghost_text(self.terminal_ghost_text())
        .viewport_rows(viewport_rows)
        .scrollbar_display_offset(scrollbar_display_offset)
        .scrollbar_visible(self.scrollbar_visible)
        .scrollbar_active(scrollbar_active)
        .scrollbar_opacity(scrollbar_opacity)
        .scrollbar_emphasis(scrollbar_emphasis)
        .scroll_y_offset(smooth_scroll_y_offset)
        .scroll_x_offset(self.output_slice_offset())
        .long_line_horizontal_scroll(logical.map(|_| TerminalLongLineHorizontalScroll {
            total_offset_px: self.horizontal_scroll_offset_px,
            max_scroll_px: self.terminal_horizontal_scroll_limit(),
            pinned_offset_px: self.pinned_horizontal_offset(),
        }))
        .scrollbar_override(self.long_line_scrollbar())
        .display_selection_spans(logical.map(|view| {
            view.selection_spans_for_display(view.selection.filter(|_| self.has_selection()))
        }))
        .performance_metrics_enabled(performance_metrics_enabled)
        .command_mark_gutter_width(self.command_mark_gutter_width());
        let terminal_element = match display_hits {
            Some((hits, selected)) => terminal_element
                .display_search_matches(hits, selected)
                .folded_search_markers(self.folded_search_markers()),
            None => terminal_element,
        };
        let terminal_element = if let Some(trail) = cursor_trail {
            let state = Rc::downgrade(&self.cursor_trail);
            let settings = self.preferences.cursor_trail.clone();
            let color = self.theme.header_foreground;
            let focus = self.focus_handle.clone();
            terminal_element.cursor_trail(trail, move |window, cx| {
                let state = state.upgrade()?;
                let input = cursor_trail_input.filter(|_| cursor_trail_active(&focus, window, cx));
                state
                    .borrow_mut()
                    .advance(input, &settings, color, Instant::now())
            })
        } else {
            terminal_element
        };
        let accepts_local_path_drop =
            cfg!(target_os = "macos") && self.session_kind() == TerminalSessionKind::LocalPty;
        let accepts_ssh_path_drop = self.session_kind() == TerminalSessionKind::SshPty;
        let accepts_external_path_drop = accepts_local_path_drop || accepts_ssh_path_drop;
        let crt_collapse = if let Some(started) = self.crt_power_off_started_at {
            let progress = (started.elapsed().as_secs_f32() / 0.26).clamp(0.0, 1.0);
            if progress < 1.0 {
                window.request_animation_frame();
            }
            progress
        } else {
            0.0
        };
        let post_process = oxideterm_gpui_terminal_view::surface::post_process(
            self.preferences.optical_bloom,
            self.preferences.crt_effect,
            crt_collapse,
        );
        let pane = TerminalSurface {
            mouse_cursor: self.displayed_snapshot().mouse_cursor,
            theme: &self.theme,
            metrics: &self.metrics,
            font_family: SharedString::from(self.preferences.font_family.clone()),
            background: if transparent_pane_base {
                rgba(0x00000000)
            } else if glass_base {
                oxideterm_gpui_ui::surface::glass_canvas_tint(
                    &self.theme.tokens,
                    self.theme.background,
                )
            } else {
                rgb(self.theme.background)
            },
            post_process,
            scrollbar_drag: self.scrollbar_drag.is_some(),
            scrollbar_hovered: self.scrollbar_hovered,
        }
        .render(&self.focus_handle, cx, |pane, cx| {
            pane.when(accepts_ssh_path_drop, |pane| {
                let accent = self.theme.tokens.ui.accent;
                pane.drag_over::<ExternalPaths>(move |style, _paths, _window, _cx| {
                    style.bg(rgba((accent << 8) | 0x1a))
                })
            })
            .can_drop(move |drag, _window, _cx| {
                accepts_external_path_drop && drag.is::<ExternalPaths>()
            })
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                if cfg!(target_os = "macos") && this.session_kind() == TerminalSessionKind::LocalPty
                {
                    let Some(input) = external_paths_for_local_terminal(paths.paths()) else {
                        return;
                    };
                    window.focus(&this.focus_handle, cx);
                    this.paste_text(&input, cx);
                    cx.stop_propagation();
                    return;
                }
                // SSH panes route dropped files to SFTP instead of typing their
                // paths into the shell; the workspace owns the upload destination.
                if this.session_kind() != TerminalSessionKind::SshPty || paths.paths().is_empty() {
                    return;
                }
                this.dropped_external_paths
                    .extend(paths.paths().iter().cloned());
                window.focus(&this.focus_handle, cx);
                cx.emit(TerminalPaneEvent::ExternalPathsDropped);
                cx.stop_propagation();
            }))
        })
        .when(
            self.scrollbar_drag.is_some() || self.horizontal_scrollbar_drag.is_some(),
            |pane| pane.child(self.render_scrollbar_drag_capture(cx)),
        );
        let pane = pane
            .when_some(background_layer, |pane, background| pane.child(background))
            .when_some(background_scrim, |pane, scrim| pane.child(scrim))
            .child(
                TerminalSurface::content_with_insets(
                    terminal_element,
                    terminal_top,
                    self.effective_padding_insets(),
                )
                .when_some(cursor_bell_layer, |inner, pulse| inner.child(pulse))
                .children(self.render_command_gutter_controls(cx))
                .children(self.render_fold_summaries(cx))
                .children(self.render_command_outline_overlay(terminal_mode, cx)),
            )
            .when_some(bell_overlay_layer, |pane, overlay| pane.child(overlay))
            .when(self.is_serial_transport(), |pane| {
                pane.child(self.render_serial_control_bar(cx))
            })
            .when(self.is_ble_transport(), |pane| {
                pane.child(self.render_ble_control_bar(cx))
            })
            .when(self.shell_ide_preparing, |pane| {
                let label = self
                    .shell_ide_progress
                    .as_ref()
                    .map(|(label, _)| label.clone())
                    .unwrap_or_else(|| {
                        self.preferences
                            .command_selection_labels
                            .shell_ide_preparing
                            .clone()
                    });
                pane.child(
                    div()
                        .absolute()
                        .bottom_3()
                        .right_3()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(self.render_terminal_toolbar_status(label))
                        .when_some(self.shell_ide_progress.as_ref(), |view, (_, percent)| {
                            view.child(div().w(px(280.0)).child(progress(
                                &self.theme.tokens,
                                *percent,
                                percent.is_none(),
                            )))
                        }),
                )
            })
            .when(self.render_transport.et_reconnecting, |pane| {
                pane.child(div().absolute().bottom_3().right_3().child(
                    self.render_terminal_toolbar_status(
                        self.preferences.reconnecting_label.clone(),
                    ),
                ))
            })
            .when(
                self.can_reconnect_ssh() || self.ssh_reconnect_pending(),
                |pane| {
                    pane.child(
                        div()
                            .absolute()
                            .bottom_3()
                            .right_3()
                            .flex()
                            .items_center()
                            .gap_3()
                            .when(self.discovery_reopen_label.is_none(), |bar| {
                                bar.child(self.render_terminal_toolbar_status(
                                    self.preferences.reconnect_hint.clone(),
                                ))
                            })
                            .child(
                                self.render_terminal_toolbar_action(
                                    if self.ssh_reconnect_pending() {
                                        self.preferences.reconnecting_label.clone()
                                    } else {
                                        self.discovery_reopen_label.clone().unwrap_or_else(|| {
                                            self.preferences.reconnect_label.clone()
                                        })
                                    },
                                    !self.ssh_reconnect_pending(),
                                    true,
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _window, cx| {
                                        if this.can_reconnect_ssh() {
                                            this.request_context_action(
                                                TerminalContextAction::Reconnect,
                                                false,
                                                cx,
                                            );
                                        }
                                        cx.stop_propagation();
                                    }),
                                ),
                            ),
                    )
                },
            )
            .when_some(tmux_state, |pane, state| {
                pane.child(self.render_tmux_control_bar(&state, cx))
            })
            .when_some(tmux_message.clone(), |pane, message| {
                pane.child(self.render_tmux_message(message, cx))
            })
            .when_some(self.tmux_prompt.clone(), |pane, prompt| {
                pane.child(self.render_tmux_prompt_overlay(&prompt, cx))
            })
            .when_some(self.render_paste_overlay(window, cx), |pane, overlay| {
                pane.child(overlay)
            })
            .when_some(
                self.kitty_file_transmission_prompt
                    .clone()
                    .filter(|_| self.paste_editor.is_none()),
                |pane, prompt| pane.child(self.render_kitty_file_transmission_confirm(prompt, cx)),
            )
            .when_some(
                self.drop_fallback_prompt.clone().filter(|_| {
                    self.paste_editor.is_none() && self.kitty_file_transmission_prompt.is_none()
                }),
                |pane, prompt| pane.child(self.render_drop_fallback_confirm(prompt, cx)),
            )
            .when_some(self.modem_progress.clone(), |pane, transfer| {
                pane.child(self.render_modem_progress_overlay(transfer, cx))
            })
            .when_some(self.context_menu.clone(), |pane, menu| {
                pane.child(self.render_terminal_context_menu(menu, window, cx))
            })
            .when_some(autosuggest_overlay, |pane, overlay| pane.child(overlay))
            .child({
                // Stack all pane-level top-right HUDs in one vertical column so
                // concurrent notices never collide at the same corner offset.
                let mut huds: Vec<AnyElement> = Vec::new();
                if self.preferences.show_performance_overlay {
                    huds.push(self.render_terminal_performance_overlay(cx));
                }
                if let Some(pill) = self.render_paste_stop_pill(cx) {
                    huds.push(pill);
                }
                if let Some(notice) = self.login_notice.as_deref() {
                    huds.push(self.render_login_progress(notice, cx));
                }
                if let Some(hint) = self.encoding_hint.clone().filter(|_| {
                    tmux_message.is_none()
                        && self.paste_editor.is_none()
                        && self.kitty_file_transmission_prompt.is_none()
                        && self.drop_fallback_prompt.is_none()
                }) {
                    huds.push(self.render_encoding_hint_banner(hint, cx));
                }
                if huds.is_empty() {
                    div().into_any_element()
                } else {
                    div()
                        .absolute()
                        .top(px(
                            self.terminal_chrome_height() + TERMINAL_HUD_TOP_RIGHT_INSET
                        ))
                        .right(px(TERMINAL_HUD_TOP_RIGHT_INSET))
                        .max_w(relative(0.95))
                        .flex()
                        .flex_col()
                        .items_end()
                        .gap(px(6.0))
                        .children(huds)
                        .into_any_element()
                }
            })
            .when(self.selected_command_mark_id.is_some(), |pane| {
                // The copy popup owns outside clicks while it is above the toolbar.
                let copying = self.context_menu.as_ref().is_some_and(|m| m.command_copy);
                if self.command_actions_available(terminal_mode)
                    && self.settings.command_marks_show_hover_actions
                    && let Some(mark) = self.selected_command_mark()
                {
                    pane.child(
                        self.render_command_mark_actions(mark, cx)
                            .when(!copying, |bar| {
                                bar.on_mouse_down_out(
                                    cx.listener(Self::dismiss_command_mark_outside),
                                )
                            }),
                    )
                } else {
                    pane.when(!copying, |pane| {
                        pane.capture_any_mouse_down(cx.listener(Self::dismiss_command_mark_outside))
                            .on_mouse_down_out(cx.listener(Self::dismiss_command_mark_outside))
                    })
                }
            });
        // A menu or toolbar can miss the lock even when the grid is clean.
        if self.render_retry.get() && self.is_presented() && !self.snapshot_dirty {
            window.request_animation_frame();
        }
        pane
    }
}

impl TerminalPane {
    fn render_scrollbar_drag_capture(&self, cx: &Context<Self>) -> AnyElement {
        let owner = cx.entity().downgrade();
        // The initiating pane owns the drag until release, including over adjacent panes.
        gpui::canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                window.set_window_cursor_style(gpui::CursorStyle::ClosedHand);
                let move_owner = owner.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase != gpui::DispatchPhase::Capture {
                        return;
                    }
                    let handled = move_owner
                        .update(cx, |pane, cx| {
                            if pane.scrollbar_drag.is_none()
                                && pane.horizontal_scrollbar_drag.is_none()
                            {
                                return false;
                            }
                            if event.pressed_button == Some(MouseButton::Left) {
                                pane.handle_mouse_move(event, cx);
                            } else {
                                // Recover if the native release happened outside the window.
                                pane.handle_mouse_up(
                                    &MouseUpEvent {
                                        button: MouseButton::Left,
                                        position: event.position,
                                        modifiers: event.modifiers,
                                        ..Default::default()
                                    },
                                    cx,
                                );
                            }
                            true
                        })
                        .unwrap_or(false);
                    if handled {
                        cx.stop_propagation();
                    }
                });
                let up_owner = owner;
                window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                    if phase != gpui::DispatchPhase::Capture || event.button != MouseButton::Left {
                        return;
                    }
                    let handled = up_owner
                        .update(cx, |pane, cx| {
                            if pane.scrollbar_drag.is_none()
                                && pane.horizontal_scrollbar_drag.is_none()
                            {
                                return false;
                            }
                            pane.handle_mouse_up(event, cx);
                            true
                        })
                        .unwrap_or(false);
                    if handled {
                        cx.stop_propagation();
                    }
                });
            },
        )
        .absolute()
        .size_full()
        .into_any_element()
    }

    fn render_terminal_autosuggest_overlay(
        &self,
        candidates: Vec<crate::command_facts::TerminalAutosuggestCandidate>,
        terminal_top: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(anchor) = self.cursor_anchor() else {
            return div().into_any_element();
        };
        let tokens = &self.theme.tokens;
        let mono_font = self.metrics.font.family.clone();
        let labels = &self.preferences.autosuggest_labels;
        let (navigation_hint, dismiss_hint) =
            terminal_autosuggest_hints(labels, cfg!(target_os = "macos"));
        let query = self.input_tracker.value.as_str();
        let row_height = tokens.metrics.ui_text_sm + tokens.metrics.ui_menu_item_padding_y * 2.0;
        let header_height = 28.0;
        let footer_height = 44.0;
        let has_long_command = candidates.iter().any(|candidate| {
            candidate.command.chars().count() > 48 || candidate.command.contains(['\n', '\r'])
        });
        let has_quick = candidates.iter().any(|candidate| {
            matches!(
                candidate.kind,
                crate::command_facts::TerminalAutosuggestCandidateKind::QuickCommand { .. }
            )
        });
        let has_history = candidates.iter().any(|candidate| {
            matches!(
                candidate.kind,
                crate::command_facts::TerminalAutosuggestCandidateKind::History
            )
        });
        let header_source = match (has_quick, has_history) {
            (true, false) => labels.quick_command_source.clone(),
            (true, true) => format!(
                "{} · {}",
                labels.quick_command_source, labels.history_source
            ),
            _ => labels.history_source.clone(),
        };
        let desired_height = header_height
            + footer_height
            + row_height * candidates.len() as f32
            + if has_long_command { 64.0 } else { 0.0 };
        let Some(bounds) =
            terminal_autosuggest_bounds(anchor, terminal_top, desired_height.min(360.0))
        else {
            return div().into_any_element();
        };
        let height = f32::from(bounds.size.height);
        if height < header_height + footer_height + row_height {
            return div().into_any_element();
        }
        // Reserve detail space for this result set, so changing selection never moves the rows.
        let preview_height =
            if has_long_command && height >= header_height + footer_height + row_height + 64.0 {
                64.0
            } else {
                0.0
            };
        let selected = self
            .autosuggest_selected_index
            .filter(|index| *index < candidates.len());
        let preview =
            (preview_height > 0.0).then(|| candidates[selected.unwrap_or(0)].command.clone());
        let mut rows = div()
            .id("terminal-autosuggest-list")
            .w_full()
            .h(px(height
                - header_height
                - footer_height
                - preview_height
                - 2.0))
            .flex_none()
            .overflow_y_scroll()
            .track_scroll(&self.autosuggest_scroll);
        for (index, candidate) in candidates.iter().enumerate() {
            let active = selected == Some(index);
            let candidate_for_click = candidate.clone();
            let display_command = if candidate.command.contains(['\n', '\r']) {
                candidate
                    .command
                    .replace("\r\n", " ↵ ")
                    .replace(['\n', '\r'], " ↵ ")
            } else {
                candidate.command.clone()
            };
            let highlights = terminal_autosuggest_highlight_ranges(&display_command, query)
                .into_iter()
                .map(|range| {
                    (
                        range,
                        gpui::HighlightStyle {
                            color: Some(rgb(tokens.ui.accent).into()),
                            ..Default::default()
                        },
                    )
                });
            let (icon_path, icon_color, quick_name) = match &candidate.kind {
                crate::command_facts::TerminalAutosuggestCandidateKind::History => {
                    ("lucide/history.svg", rgb(tokens.ui.text_muted), None)
                }
                crate::command_facts::TerminalAutosuggestCandidateKind::QuickCommand {
                    name,
                    ..
                } => ("lucide/zap.svg", rgb(tokens.ui.accent), Some(name.clone())),
            };
            let remove_command = matches!(
                candidate.kind,
                crate::command_facts::TerminalAutosuggestCandidateKind::History
            )
            .then(|| zeroize::Zeroizing::new(candidate.command.clone()));
            rows = rows.child(
                div()
                    .id(("terminal-autosuggest-row", index))
                    .group("terminal-autosuggest-row")
                    .w_full()
                    .h(px(row_height))
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .px(px(10.0))
                    .border_l_2()
                    .border_color(if active {
                        rgb(tokens.ui.accent)
                    } else {
                        rgba(0x00000000)
                    })
                    .bg(if active {
                        rgb(tokens.ui.bg_active)
                    } else {
                        rgba(0x00000000)
                    })
                    .text_size(px(tokens.metrics.ui_text_sm))
                    .line_height(px(20.0))
                    .cursor_pointer()
                    .hover(|row| row.bg(rgb(tokens.ui.bg_hover)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.accept_terminal_autosuggest_candidate(
                                &candidate_for_click,
                                false,
                                cx,
                            );
                            cx.stop_propagation();
                        }),
                    )
                    .child(
                        gpui::svg()
                            .path(icon_path)
                            .size(px(14.0))
                            .flex_none()
                            .text_color(icon_color),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_family(mono_font.clone())
                            .child(
                                gpui::StyledText::new(display_command).with_highlights(highlights),
                            ),
                    )
                    .when_some(quick_name, |row, name| {
                        let name_highlights = terminal_autosuggest_highlight_ranges(&name, query)
                            .into_iter()
                            .map(|range| {
                                (
                                    range,
                                    gpui::HighlightStyle {
                                        color: Some(rgb(tokens.ui.accent).into()),
                                        font_weight: Some(gpui::FontWeight::SEMIBOLD),
                                        ..Default::default()
                                    },
                                )
                            });
                        row.child(
                            div()
                                .max_w(px(150.0))
                                .flex_none()
                                .truncate()
                                .rounded(px(tokens.radii.sm))
                                .bg(rgba((tokens.ui.accent << 8) | 0x1a))
                                .px(px(6.0))
                                .py(px(1.0))
                                .text_size(px(10.0))
                                .line_height(px(14.0))
                                .text_color(rgb(tokens.ui.text_secondary))
                                .child(
                                    gpui::StyledText::new(name).with_highlights(name_highlights),
                                ),
                        )
                    })
                    .when_some(remove_command, |row, remove_command| {
                        row.child(
                            div()
                                .id(("terminal-autosuggest-remove", index))
                                .size(px(20.0))
                                .flex_none()
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(tokens.radii.sm))
                                .when(!active, |button| {
                                    button
                                        .invisible()
                                        .group_hover("terminal-autosuggest-row", |style| {
                                            style.visible()
                                        })
                                })
                                .hover(|button| button.bg(rgb(tokens.ui.bg_hover)))
                                .child(
                                    gpui::svg()
                                        .path("lucide/trash-2.svg")
                                        .size(px(13.0))
                                        .text_color(rgb(tokens.ui.text_muted)),
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        this.remove_terminal_autosuggest_command(
                                            &remove_command,
                                            cx,
                                        );
                                        cx.stop_propagation();
                                    }),
                                ),
                        )
                    }),
            );
        }
        let menu = menu_content(tokens)
            .p_0()
            .w(bounds.size.width)
            .min_w_0()
            .h(bounds.size.height)
            .flex()
            .flex_col()
            .line_height(px(18.0))
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .h(px(header_height))
                    .flex_none()
                    .px(px(12.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .border_b_1()
                    .border_color(rgb(tokens.ui.border))
                    .text_size(px(tokens.metrics.ui_text_xs))
                    .text_color(rgb(tokens.ui.text_muted))
                    .child(header_source)
                    .child(
                        self.preferences
                            .i18n
                            .t_count("terminal.autosuggest.matches", candidates.len() as u64),
                    ),
            )
            .child(
                div().relative().w_full().flex_none().child(rows).child(
                    oxideterm_gpui_ui::scroll::Scrollbar::new(&self.autosuggest_scroll)
                        .id("terminal-autosuggest-scrollbar"),
                ),
            )
            .when_some(preview, |menu, command| {
                use oxideterm_gpui_ui::scroll::ScrollableElement;
                menu.child(
                    div()
                        .h(px(preview_height))
                        .flex_none()
                        .w_full()
                        .border_t_1()
                        .border_color(rgb(tokens.ui.border))
                        .px(px(12.0))
                        .py(px(6.0))
                        .font_family(mono_font.clone())
                        .text_size(px(tokens.metrics.ui_text_xs))
                        .whitespace_normal()
                        .overflow_y_scrollbar()
                        .id(("terminal-autosuggest-preview", selected.unwrap_or(0)))
                        .child(div().w_full().child(command)),
                )
            })
            .child(
                div()
                    .h(px(footer_height))
                    .flex_none()
                    .w_full()
                    .overflow_hidden()
                    .border_t_1()
                    .border_color(rgb(tokens.ui.border))
                    .px(px(12.0))
                    .py(px(4.0))
                    .text_size(px(10.0))
                    .line_height(px(16.0))
                    .text_color(rgb(tokens.ui.text_muted))
                    .child(div().truncate().child(navigation_hint))
                    .child(div().truncate().child(dismiss_hint)),
            );
        div()
            .absolute()
            .left(bounds.origin.x)
            .top(bounds.origin.y)
            .child(overlay_content_boundary(menu))
            .into_any_element()
    }

    fn drop_retired_images(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let retired = self.image_cache.take_retired_images();
        if !retired.is_empty() {
            self.memory_stats_dirty = true;
        }
        for image in retired {
            // GPUI keeps painted RenderImage values in the window sprite atlas
            // until the owner explicitly drops the image id.
            cx.drop_image(image, Some(window));
        }
        for image in self.background_image_cache.take_retired_images() {
            // Background blur images use the same atlas path as terminal images.
            cx.drop_image(image, Some(window));
        }
    }

    fn send_tmux_action(&mut self, action: TmuxAction, cx: &mut Context<Self>) {
        if self.terminal.lock().tmux_action(action).unwrap_or(false) {
            self.snapshot_dirty = true;
            cx.notify();
        }
    }

    fn open_tmux_prompt(&mut self, kind: TmuxPromptKind, value: String, cx: &mut Context<Self>) {
        self.tmux_prompt = Some(TmuxPromptState { kind, value });
        self.marked_text = None;
        cx.notify();
    }

    pub(super) fn cancel_tmux_prompt(&mut self, cx: &mut Context<Self>) {
        self.tmux_prompt = None;
        self.marked_text = None;
        cx.notify();
    }

    pub(super) fn submit_tmux_prompt(&mut self, cx: &mut Context<Self>) {
        let Some(prompt) = self.tmux_prompt.take() else {
            return;
        };
        let input_is_empty = match &prompt.kind {
            TmuxPromptKind::Command => prompt.value.trim().is_empty(),
            _ => prompt.value.is_empty(),
        };
        if input_is_empty {
            self.tmux_prompt = Some(prompt);
            return;
        }
        let action = match prompt.kind {
            TmuxPromptKind::RenameSession(id) => TmuxAction::RenameSession {
                id,
                name: prompt.value,
            },
            TmuxPromptKind::RenameWindow(id) => TmuxAction::RenameWindow {
                id,
                name: prompt.value,
            },
            TmuxPromptKind::Command => TmuxAction::RunCommand(prompt.value),
        };
        self.marked_text = None;
        self.send_tmux_action(action, cx);
    }

    fn render_tmux_control_bar(&self, state: &TmuxUiState, cx: &mut Context<Self>) -> AnyElement {
        let labels = &self.preferences.tmux_labels;
        let mut information = Vec::<AnyElement>::new();
        let mut controls = Vec::<AnyElement>::new();
        information.push(self.render_terminal_toolbar_status(if state.ready {
            labels.tmux.clone()
        } else {
            format!("{} · {}", labels.tmux, labels.initializing)
        }));
        for session in state.sessions.iter() {
            let session_id = session.id;
            information.push(
                self.render_terminal_toolbar_action(
                    format!("${session_id} {}", session.name),
                    state.ready,
                    session.active,
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _event: &MouseDownEvent, window, cx| {
                        window.prevent_default();
                        cx.stop_propagation();
                        this.send_tmux_action(TmuxAction::SelectSession(session_id), cx);
                    }),
                )
                .into_any_element(),
            );
        }
        if let Some(session) = state.sessions.iter().find(|session| session.active) {
            let session_id = session.id;
            let session_name = session.name.clone();
            controls.push(
                self.render_terminal_toolbar_action(
                    labels.rename_session.clone(),
                    state.ready,
                    false,
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _event: &MouseDownEvent, window, cx| {
                        window.prevent_default();
                        cx.stop_propagation();
                        this.open_tmux_prompt(
                            TmuxPromptKind::RenameSession(session_id),
                            session_name.clone(),
                            cx,
                        );
                    }),
                )
                .into_any_element(),
            );
        }
        for tmux_window in state.windows.iter() {
            let window_id = tmux_window.id;
            information.push(
                self.render_terminal_toolbar_action(
                    format!(
                        "{}:{}{}",
                        tmux_window.index, tmux_window.name, tmux_window.flags
                    ),
                    state.ready,
                    tmux_window.active,
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _event: &MouseDownEvent, window, cx| {
                        window.prevent_default();
                        cx.stop_propagation();
                        this.send_tmux_action(TmuxAction::SelectWindow(window_id), cx);
                    }),
                )
                .into_any_element(),
            );
        }
        if let Some(tmux_window) = state.windows.iter().find(|window| window.active) {
            let window_id = tmux_window.id;
            let window_name = tmux_window.name.clone();
            controls.push(
                self.render_terminal_toolbar_action(
                    labels.rename_window.clone(),
                    state.ready,
                    false,
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _event: &MouseDownEvent, window, cx| {
                        window.prevent_default();
                        cx.stop_propagation();
                        this.open_tmux_prompt(
                            TmuxPromptKind::RenameWindow(window_id),
                            window_name.clone(),
                            cx,
                        );
                    }),
                )
                .into_any_element(),
            );
        }
        controls.push(
            self.render_terminal_toolbar_action(labels.command.clone(), state.ready, false)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _event: &MouseDownEvent, window, cx| {
                        window.prevent_default();
                        cx.stop_propagation();
                        this.open_tmux_prompt(TmuxPromptKind::Command, String::new(), cx);
                    }),
                )
                .into_any_element(),
        );

        let actions = [
            (
                labels.previous_window.clone(),
                TmuxAction::PreviousWindow,
                true,
            ),
            (labels.next_window.clone(), TmuxAction::NextWindow, true),
            (labels.new_session.clone(), TmuxAction::NewSession, true),
            (
                labels.close_session.clone(),
                TmuxAction::CloseSession,
                state.sessions.len() > 1,
            ),
            (labels.new_window.clone(), TmuxAction::NewWindow, true),
            (
                labels.split_horizontal.clone(),
                TmuxAction::SplitHorizontal,
                true,
            ),
            (
                labels.split_vertical.clone(),
                TmuxAction::SplitVertical,
                true,
            ),
            (
                labels.resize_left.clone(),
                TmuxAction::ResizePaneLeft,
                state.pane_count > 1,
            ),
            (
                labels.resize_right.clone(),
                TmuxAction::ResizePaneRight,
                state.pane_count > 1,
            ),
            (
                labels.resize_up.clone(),
                TmuxAction::ResizePaneUp,
                state.pane_count > 1,
            ),
            (
                labels.resize_down.clone(),
                TmuxAction::ResizePaneDown,
                state.pane_count > 1,
            ),
            (
                labels.close_pane.clone(),
                TmuxAction::ClosePane,
                state.pane_count > 1,
            ),
            (
                labels.close_window.clone(),
                TmuxAction::CloseWindow,
                !state.windows.is_empty(),
            ),
            (labels.detach.clone(), TmuxAction::Detach, true),
        ];
        if state.pane_in_mode {
            controls.push(
                self.render_terminal_toolbar_action(labels.cancel_mode.clone(), state.ready, true)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _event: &MouseDownEvent, window, cx| {
                            window.prevent_default();
                            cx.stop_propagation();
                            this.send_tmux_action(TmuxAction::CancelPaneMode, cx);
                        }),
                    )
                    .into_any_element(),
            );
        }
        for (label, action, enabled) in actions {
            controls.push(
                self.render_terminal_toolbar_action(label, state.ready && enabled, false)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _event: &MouseDownEvent, window, cx| {
                            window.prevent_default();
                            cx.stop_propagation();
                            if enabled {
                                this.send_tmux_action(action.clone(), cx);
                            }
                        }),
                    )
                    .into_any_element(),
            );
        }
        if let Some(error) = &state.error {
            information.push(self.render_terminal_toolbar_status(if error.is_empty() {
                labels.command_failed.clone()
            } else {
                format!("{} · {error}", labels.command_failed)
            }));
        }

        self.render_terminal_control_bar(
            self.render_terminal_toolbar_row(information),
            self.render_terminal_toolbar_row(controls),
            cx,
        )
    }

    fn render_tmux_prompt_overlay(
        &self,
        prompt: &TmuxPromptState,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let labels = &self.preferences.tmux_labels;
        let title = match prompt.kind {
            TmuxPromptKind::RenameSession(_) => labels.rename_session.clone(),
            TmuxPromptKind::RenameWindow(_) => labels.rename_window.clone(),
            TmuxPromptKind::Command => labels.command_prompt.clone(),
        };
        let placeholder = match prompt.kind {
            TmuxPromptKind::Command => labels.command_placeholder.clone(),
            _ => labels.name_placeholder.clone(),
        };
        let mut value = prompt.value.clone();
        if let Some(marked_text) = &self.marked_text {
            value.push_str(marked_text);
        }
        let input_text = if value.is_empty() { placeholder } else { value };
        let input_color = if prompt.value.is_empty() && self.marked_text.is_none() {
            serial_color_alpha(self.theme.foreground, 0x77)
        } else {
            self.theme.foreground
        };
        let submit_enabled = match &prompt.kind {
            TmuxPromptKind::Command => !prompt.value.trim().is_empty(),
            _ => !prompt.value.is_empty(),
        };

        let tokens = &self.theme.tokens;
        let modern = tokens.is_modern_shell();
        let dialog_radius = if modern {
            tokens.radii.modern_modal()
        } else {
            tokens.radii.lg
        };
        div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .bottom_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000055))
            .on_mouse_down(MouseButton::Left, |_event, _window, cx: &mut App| {
                cx.stop_propagation();
            })
            .child(
                div()
                    .w(px(480.0))
                    .rounded(px(dialog_radius))
                    .when(modern, |dialog| dialog.clip_rounded())
                    .border_1()
                    .border_color(rgba(serial_color_alpha(self.theme.foreground, 0x44)))
                    .bg(rgba(serial_color_alpha(self.theme.background, 0xfa)))
                    .shadow(oxideterm_gpui_ui::surface::theme_overlay_shadow(
                        &self.theme.tokens,
                    ))
                    .p(px(16.0))
                    .child(
                        div()
                            .mb(px(12.0))
                            .text_size(px(14.0))
                            .font_weight(FontWeight::MEDIUM)
                            .child(title),
                    )
                    .child(
                        div()
                            .h(px(36.0))
                            .px(px(10.0))
                            .flex()
                            .items_center()
                            .rounded(px(tokens.radii.sm))
                            .border_1()
                            .border_color(rgba(serial_color_alpha(self.theme.foreground, 0x55)))
                            .bg(rgba(serial_color_alpha(self.theme.background, 0xff)))
                            .text_color(rgb(input_color))
                            .overflow_hidden()
                            .child(input_text),
                    )
                    .child(
                        div()
                            .mt(px(14.0))
                            .flex()
                            .justify_end()
                            .gap(px(8.0))
                            .child(
                                self.render_serial_control_button(
                                    labels.cancel.clone(),
                                    true,
                                    false,
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _event, _window, cx| {
                                        this.cancel_tmux_prompt(cx);
                                    }),
                                ),
                            )
                            .child(
                                self.render_serial_control_button(
                                    labels.confirm.clone(),
                                    submit_enabled,
                                    true,
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _event, _window, cx| {
                                        if submit_enabled {
                                            this.submit_tmux_prompt(cx);
                                        }
                                    }),
                                ),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn render_tmux_message(
        &self,
        (generation, message): (u64, String),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let modern = self.theme.tokens.is_modern_shell();
        let message_radius = if modern {
            self.theme.tokens.radii.modern_toast()
        } else {
            self.theme.tokens.radii.md
        };
        div()
            .absolute()
            .top(px(self.terminal_control_bar_height() + 8.0))
            .right(px(8.0))
            .max_w(px(520.0))
            .rounded(px(message_radius))
            .when(modern, |banner| banner.clip_rounded())
            .border_1()
            .border_color(rgba(serial_color_alpha(self.theme.foreground, 0x44)))
            .bg(rgba(serial_color_alpha(self.theme.background, 0xf5)))
            .shadow(oxideterm_gpui_ui::surface::theme_overlay_shadow(
                &self.theme.tokens,
            ))
            .px(px(12.0))
            .py(px(8.0))
            .flex()
            .items_center()
            .gap(px(10.0))
            .child(div().flex_1().child(message))
            .child(
                div()
                    .cursor_pointer()
                    .text_color(rgba(serial_color_alpha(self.theme.foreground, 0x99)))
                    .child("×")
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _event, _window, cx| {
                            this.dismissed_tmux_message_generation = generation;
                            cx.notify();
                        }),
                    ),
            )
            .into_any_element()
    }

    fn render_encoding_hint_banner(
        &self,
        hint: EncodingHint,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let labels = &self.preferences.command_selection_labels;
        let tokens = self.theme.tokens;
        let dismiss_label = labels.encoding_hint_dismiss.clone();
        let candidates: Vec<TerminalEncoding> = hint
            .suggestions
            .into_iter()
            .filter(|encoding| !encoding.is_utf8())
            .take(2)
            .collect();

        let modern = tokens.is_modern_shell();
        let banner_radius = if modern {
            tokens.radii.modern_toast()
        } else {
            tokens.radii.md
        };
        div()
            .id("terminal-encoding-hint-banner")
            .max_w(px(520.0))
            .rounded(px(banner_radius))
            .when(modern, |banner| banner.clip_rounded())
            .border_1()
            .border_color(rgba(serial_color_alpha(self.theme.foreground, 0x44)))
            .bg(rgba(serial_color_alpha(self.theme.background, 0xf5)))
            .shadow(oxideterm_gpui_ui::surface::theme_overlay_shadow(
                &self.theme.tokens,
            ))
            .px(px(10.0))
            .py(px(6.0))
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.0))
            .on_mouse_down(MouseButton::Left, |_event, _window, cx: &mut App| {
                cx.stop_propagation();
            })
            .child(
                div()
                    .text_size(px(12.0))
                    .text_color(rgb(self.theme.foreground))
                    .child(labels.encoding_hint_detected.clone()),
            )
            .children(candidates.into_iter().enumerate().map(|(index, encoding)| {
                self.render_terminal_toolbar_action(
                    encoding.display_name().to_string(),
                    true,
                    index == 0,
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _event: &MouseDownEvent, window, cx| {
                        window.prevent_default();
                        cx.stop_propagation();
                        this.set_session_encoding(encoding, cx);
                    }),
                )
            }))
            .child(
                icon_button(
                    &tokens,
                    gpui::svg()
                        .path("lucide/x.svg")
                        .size(px(12.0))
                        .text_color(rgb(tokens.ui.text_muted))
                        .into_any_element(),
                    IconButtonOptions::opaque_toolbar(20.0, ButtonRadius::Sm),
                )
                .id("terminal-encoding-hint-dismiss")
                .role(gpui::Role::Button)
                .aria_label(dismiss_label)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _event: &MouseDownEvent, window, cx| {
                        window.prevent_default();
                        cx.stop_propagation();
                        this.dismiss_encoding_hint(cx);
                    }),
                ),
            )
            .into_any_element()
    }

    /// Send and display mode controls shared by raw byte streams (serial and BLE).
    fn render_transport_option_controls(
        &self,
        options: &SerialRuntimeOptions,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let labels = &self.preferences.serial_control_labels;
        let send_mode_label = format!(
            "{} {}",
            labels.send_mode,
            serial_send_mode_label(options.send_mode, labels)
        );
        let display_mode_label = format!(
            "{} {}",
            labels.display_mode,
            serial_display_mode_label(options.display_mode, labels)
        );
        let line_ending_label = format!(
            "{} {}",
            labels.line_ending,
            serial_line_ending_label(options.line_ending, labels)
        );
        let output_line_ending_label = format!(
            "{} {}",
            labels.output_line_ending,
            serial_line_ending_label(options.output_line_ending, labels)
        );
        let local_echo_label = format!(
            "{} {}",
            labels.local_echo,
            if options.local_echo {
                &labels.on
            } else {
                &labels.off
            }
        );
        let encoding_label = format!(
            "{} {}",
            labels.encoding,
            self.preferences.terminal_encoding.display_name()
        );

        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(self.theme.tokens.spacing.one))
            .child(
                self.render_terminal_toolbar_action(
                    send_mode_label,
                    true,
                    matches!(options.send_mode, SerialSendMode::Hex),
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _event: &MouseDownEvent, window, cx| {
                        window.prevent_default();
                        cx.stop_propagation();
                        this.cycle_serial_send_mode(cx);
                    }),
                ),
            )
            .child(self.render_terminal_toolbar_separator())
            .child(
                self.render_terminal_toolbar_action(
                    display_mode_label,
                    true,
                    !matches!(options.display_mode, SerialDisplayMode::Text),
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _event: &MouseDownEvent, window, cx| {
                        window.prevent_default();
                        cx.stop_propagation();
                        this.cycle_serial_display_mode(cx);
                    }),
                ),
            )
            .child(self.render_terminal_toolbar_separator())
            .child(
                self.render_terminal_toolbar_action(
                    line_ending_label,
                    true,
                    !matches!(options.line_ending, SerialLineEnding::None),
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _event: &MouseDownEvent, window, cx| {
                        window.prevent_default();
                        cx.stop_propagation();
                        this.cycle_serial_line_ending(cx);
                    }),
                ),
            )
            .child(self.render_terminal_toolbar_separator())
            .child(
                self.render_terminal_toolbar_action(
                    output_line_ending_label,
                    true,
                    !matches!(options.output_line_ending, SerialLineEnding::None),
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _event: &MouseDownEvent, window, cx| {
                        window.prevent_default();
                        cx.stop_propagation();
                        this.cycle_serial_output_line_ending(cx);
                    }),
                ),
            )
            .child(self.render_terminal_toolbar_separator())
            .child(
                self.render_terminal_toolbar_action(local_echo_label, true, options.local_echo)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _event: &MouseDownEvent, window, cx| {
                            window.prevent_default();
                            cx.stop_propagation();
                            this.toggle_serial_local_echo(cx);
                        }),
                    ),
            )
            .child(self.render_terminal_toolbar_separator())
            .child(
                self.render_terminal_toolbar_action(
                    encoding_label,
                    true,
                    !self.preferences.terminal_encoding.is_utf8(),
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, event: &MouseDownEvent, window, cx| {
                        window.prevent_default();
                        cx.stop_propagation();
                        window.focus(&this.focus_handle, cx);
                        this.open_terminal_context_menu(event, cx);
                        if let Some(menu) = this.context_menu.as_mut() {
                            menu.encoding_menu = true;
                        }
                    }),
                ),
            )
    }

    fn render_ble_control_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(status) = self.render_transport.ble.as_deref() else {
            return div().into_any_element();
        };
        let labels = &self.preferences.serial_control_labels;
        let state_label = ble_connection_label(status, labels);
        let information_row = div()
            .size_full()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(self.theme.tokens.spacing.one))
            .px(px(10.0))
            .child(
                div()
                    .min_w(px(180.0))
                    .flex_1()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .truncate()
                    .text_size(px(12.0))
                    .text_color(rgb(self.theme.foreground))
                    .child(format!(
                        "{} · {} · {}{}",
                        labels.ble,
                        status.config.device_label,
                        oxideterm_ble::service_display_name(&status.config.service_uuid),
                        status
                            .negotiated_mtu
                            .map(|mtu| format!(" · MTU {}", mtu))
                            .unwrap_or_default(),
                    )),
            )
            .child(self.render_terminal_toolbar_separator())
            .child(self.render_terminal_toolbar_status(state_label));
        let control_row = div()
            .size_full()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(self.theme.tokens.spacing.one))
            .px(px(10.0))
            .child(self.render_transport_option_controls(&status.runtime_options, cx))
            .child(self.render_terminal_toolbar_separator())
            .child(
                self.render_terminal_toolbar_action(
                    self.preferences.modem_labels.binary_transfer.clone(),
                    status.lifecycle.is_running() && !self.modem_prompt_active,
                    false,
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, event: &MouseDownEvent, window, cx| {
                        window.prevent_default();
                        cx.stop_propagation();
                        if this.modem_prompt_active || !this.lifecycle().is_running() {
                            return;
                        }
                        window.focus(&this.focus_handle, cx);
                        this.open_terminal_context_menu(event, cx);
                        if let Some(menu) = this.context_menu.as_mut() {
                            menu.serial_transfer_menu = true;
                        }
                    }),
                ),
            )
            .child(self.render_terminal_toolbar_separator())
            .children(self.render_toolbar_actions(cx));
        self.render_terminal_control_bar(information_row, control_row, cx)
    }

    /// Embedder-pushed toolbar chips, only rendered on the BLE control bar
    /// where plugin surfaces operate. Clicking an enabled chip reports its id
    /// to the embedder, which owns the semantics; disabled chips only expose
    /// their hint tooltip. The mouse handlers stop propagation so the click
    /// never reaches the pane-surface focus or container activation handlers —
    /// the embedder activates the pane itself.
    fn render_toolbar_actions(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        self.toolbar_actions
            .iter()
            .map(|spec| {
                if spec.enabled {
                    let invoke = cx.listener({
                        let id = spec.id.clone();
                        move |_this, _event: &MouseDownEvent, window, cx| {
                            window.prevent_default();
                            cx.stop_propagation();
                            cx.emit(TerminalPaneEvent::ToolbarActionInvoked { id: id.clone() });
                        }
                    });
                    self.render_terminal_toolbar_action(spec.label.clone(), true, spec.active)
                        .on_mouse_down(MouseButton::Left, invoke)
                        .into_any_element()
                } else {
                    let tokens = self.theme.tokens;
                    let hint = spec.disabled_hint.clone().unwrap_or_default();
                    self.render_terminal_toolbar_action(spec.label.clone(), false, false)
                        .id(SharedString::from(format!("toolbar-action-{}", spec.id)))
                        .tooltip(move |_, cx| {
                            oxideterm_gpui_ui::tooltip::tooltip_view(tokens, hint.clone(), None, cx)
                        })
                        .into_any_element()
                }
            })
            .collect()
    }

    fn render_serial_control_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(status) = self.render_transport.serial.as_deref() else {
            return div().into_any_element();
        };
        let labels = &self.preferences.serial_control_labels;
        let running = status.lifecycle.is_running();
        let lifecycle = serial_lifecycle_label(&status.lifecycle, labels);
        let port_state = match status.port_available {
            Some(true) => labels.port_available.clone(),
            Some(false) => labels.port_missing.clone(),
            None => labels.port_unknown.clone(),
        };
        let dtr_label = format!(
            "{} {}",
            labels.dtr,
            if status.control_state.data_terminal_ready {
                &labels.on
            } else {
                &labels.off
            }
        );
        let rts_label = format!(
            "{} {}",
            labels.rts,
            if status.control_state.request_to_send {
                &labels.on
            } else {
                &labels.off
            }
        );

        let information_row = div()
            .size_full()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(self.theme.tokens.spacing.one))
            .px(px(10.0))
            .child(
                div()
                    .min_w(px(180.0))
                    .flex_1()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .truncate()
                    .text_size(px(12.0))
                    .text_color(rgb(self.theme.foreground))
                    .child(format!(
                        "{} · {} · {} · {}",
                        labels.serial,
                        status.config.port_path,
                        serial_config_summary(&status.config, labels),
                        lifecycle
                    )),
            )
            .child(self.render_terminal_toolbar_separator())
            .child(self.render_terminal_toolbar_status(port_state));
        let control_row = div()
            .size_full()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(self.theme.tokens.spacing.one))
            .px(px(10.0))
            .child(self.render_transport_option_controls(&status.runtime_options, cx))
            .child(self.render_terminal_toolbar_separator())
            .child(
                self.render_terminal_toolbar_action(labels.refresh.clone(), true, false)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _event: &MouseDownEvent, window, cx| {
                            window.prevent_default();
                            cx.stop_propagation();
                            this.refresh_serial_port_presence(cx);
                        }),
                    ),
            )
            .child(self.render_terminal_toolbar_separator())
            .child(
                self.render_terminal_toolbar_action(labels.send_break.clone(), running, false)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _event: &MouseDownEvent, window, cx| {
                            window.prevent_default();
                            cx.stop_propagation();
                            this.send_serial_break(cx);
                        }),
                    ),
            )
            .child(self.render_terminal_toolbar_separator())
            .child(
                self.render_terminal_toolbar_action(
                    dtr_label,
                    running,
                    status.control_state.data_terminal_ready,
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _event: &MouseDownEvent, window, cx| {
                        window.prevent_default();
                        cx.stop_propagation();
                        let Some(status) = this.serial_status() else {
                            return;
                        };
                        this.set_serial_control_line(
                            SerialControlLine::DataTerminalReady,
                            !status.control_state.data_terminal_ready,
                            cx,
                        );
                    }),
                ),
            )
            .child(self.render_terminal_toolbar_separator())
            .child(
                self.render_terminal_toolbar_action(
                    rts_label,
                    running,
                    status.control_state.request_to_send,
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _event: &MouseDownEvent, window, cx| {
                        window.prevent_default();
                        cx.stop_propagation();
                        let Some(status) = this.serial_status() else {
                            return;
                        };
                        this.set_serial_control_line(
                            SerialControlLine::RequestToSend,
                            !status.control_state.request_to_send,
                            cx,
                        );
                    }),
                ),
            );

        let control_row = control_row
            .child(self.render_terminal_toolbar_separator())
            .child(
                self.render_terminal_toolbar_action(
                    self.preferences.modem_labels.binary_transfer.clone(),
                    running && !self.modem_prompt_active,
                    false,
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, event: &MouseDownEvent, window, cx| {
                        window.prevent_default();
                        cx.stop_propagation();
                        if this.modem_prompt_active || !this.lifecycle().is_running() {
                            return;
                        }
                        window.focus(&this.focus_handle, cx);
                        this.open_terminal_context_menu(event, cx);
                        if let Some(menu) = this.context_menu.as_mut() {
                            menu.serial_transfer_menu = true;
                        }
                    }),
                ),
            );

        self.render_terminal_control_bar(information_row, control_row, cx)
    }

    fn terminal_control_bar_height(&self) -> f32 {
        TERMINAL_CONTROL_ROW_HEIGHT * if self.control_bar_expanded { 2.0 } else { 1.0 }
    }

    pub(super) fn terminal_chrome_height(&self) -> f32 {
        if self.is_serial_transport()
            || self.is_ble_transport()
            || self.render_transport.tmux.is_some()
        {
            self.terminal_control_bar_height()
        } else {
            0.0
        }
    }

    fn render_terminal_control_bar(
        &self,
        information: gpui::Div,
        controls: gpui::Div,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tokens = self.theme.tokens;
        let label = if self.control_bar_expanded {
            self.preferences.control_bar_collapse_label.clone()
        } else {
            self.preferences.control_bar_expand_label.clone()
        };
        let toggle = icon_button(
            &tokens,
            gpui::svg()
                .path(if self.control_bar_expanded {
                    "lucide/chevron-down.svg"
                } else {
                    "lucide/chevron-right.svg"
                })
                .size(px(14.0))
                .text_color(rgb(tokens.ui.text_muted))
                .into_any_element(),
            IconButtonOptions::opaque_toolbar(22.0, ButtonRadius::Sm),
        )
        .id("terminal-toolbar-toggle")
        .flex_none()
        .ml(px(tokens.spacing.two))
        .role(gpui::Role::Button)
        .aria_label(label.clone())
        .aria_expanded(self.control_bar_expanded)
        .tooltip(move |_, cx| {
            oxideterm_gpui_ui::tooltip::tooltip_view(tokens, label.clone(), None, cx)
        })
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
                this.control_bar_expanded = !this.control_bar_expanded;
                cx.notify();
            }),
        );
        div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .h(px(self.terminal_control_bar_height()))
            .flex()
            .flex_col()
            .border_b_1()
            .border_color(rgba(serial_color_alpha(self.theme.foreground, 0x33)))
            .bg(rgba(serial_color_alpha(self.theme.background, 0xf0)))
            .on_mouse_down(MouseButton::Left, |_event, _window, cx: &mut App| {
                cx.stop_propagation();
            })
            .child(
                div()
                    .id("terminal-toolbar-information")
                    .w_full()
                    .min_h(px(0.0))
                    .flex_1()
                    .flex()
                    .items_center()
                    .child(toggle)
                    .child(
                        div()
                            .min_w(px(0.0))
                            .h_full()
                            .flex_1()
                            .child(div().size_full().overflow_x_scrollbar().child(information)),
                    ),
            )
            .when(self.control_bar_expanded, |bar| {
                // The controls own a separate scroll scope and release their height when hidden.
                bar.child(
                    div()
                        .id("terminal-toolbar-controls")
                        .w_full()
                        .min_h(px(0.0))
                        .flex_1()
                        .child(div().size_full().overflow_x_scrollbar().child(controls)),
                )
            })
            .into_any_element()
    }

    fn render_terminal_toolbar_row(&self, items: Vec<AnyElement>) -> gpui::Div {
        let mut row = div()
            .size_full()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(self.theme.tokens.spacing.one))
            .px(px(8.0));
        for (index, item) in items.into_iter().enumerate() {
            if index > 0 {
                row = row.child(self.render_terminal_toolbar_separator());
            }
            row = row.child(item);
        }
        row
    }

    fn render_terminal_toolbar_separator(&self) -> gpui::Div {
        separator(&self.theme.tokens, SeparatorOrientation::Vertical).h(px(12.0))
    }

    fn render_terminal_toolbar_action(
        &self,
        label: String,
        enabled: bool,
        active: bool,
    ) -> gpui::Div {
        context_chip(
            &self.theme.tokens,
            ContextChipOptions::new()
                .disabled(!enabled)
                .radius(ButtonRadius::Sm)
                .border_color(rgba(0x00000000))
                .text_color(rgb(if active {
                    self.theme.tokens.ui.accent
                } else {
                    self.theme.foreground
                })),
            None,
            div().whitespace_nowrap().child(label).into_any_element(),
            Vec::new(),
        )
        .when(!enabled, |control| control.opacity(0.45))
    }

    fn render_terminal_toolbar_status(&self, label: String) -> AnyElement {
        div()
            .flex_none()
            .whitespace_nowrap()
            .text_size(px(11.0))
            .text_color(rgb(self.theme.tokens.ui.text_muted))
            .child(label)
            .into_any_element()
    }

    fn render_serial_control_button(
        &self,
        label: String,
        enabled: bool,
        active: bool,
    ) -> gpui::Div {
        let foreground = if active {
            self.theme.tokens.ui.accent_text
        } else {
            self.theme.foreground
        };
        let background = if active {
            self.theme.tokens.ui.accent
        } else {
            self.theme.background
        };
        let hover_background = if active {
            self.theme.tokens.ui.accent_hover
        } else {
            background
        };
        div()
            .flex_none()
            .rounded(px(SERIAL_CONTROL_BUTTON_RADIUS))
            .border_1()
            .border_color(rgba(serial_color_alpha(self.theme.foreground, 0x2d)))
            .bg(rgba(serial_color_alpha(
                background,
                if active { 0xff } else { 0x00 },
            )))
            .px(px(9.0))
            .h(px(22.0))
            .flex()
            .items_center()
            .cursor_pointer()
            .text_size(px(11.0))
            .text_color(rgba(serial_color_alpha(
                foreground,
                if enabled { 0xff } else { 0x66 },
            )))
            .when(!enabled, |button| button.opacity(0.45))
            .hover(move |button| {
                if enabled {
                    button.bg(rgba(serial_color_alpha(
                        hover_background,
                        if active { 0xff } else { 0x22 },
                    )))
                } else {
                    button
                }
            })
            .child(label)
    }
}

fn serial_lifecycle_label(
    lifecycle: &TerminalLifecycle,
    labels: &TerminalSerialControlLabels,
) -> String {
    match lifecycle {
        TerminalLifecycle::Running => labels.connected.clone(),
        TerminalLifecycle::Exited(_) => labels.disconnected.clone(),
        TerminalLifecycle::Closed => labels.closed.clone(),
    }
}

fn ble_connection_label(
    status: &TerminalBleStatus,
    labels: &TerminalSerialControlLabels,
) -> String {
    let connection_label = match status.connection_status {
        BleConnectionStatus::Connected => labels.connected.clone(),
        BleConnectionStatus::Connecting => labels.connecting.clone(),
        BleConnectionStatus::Disconnected => labels.disconnected.clone(),
    };
    match status.lifecycle {
        TerminalLifecycle::Running => connection_label,
        TerminalLifecycle::Exited(_) => labels.disconnected.clone(),
        TerminalLifecycle::Closed => labels.closed.clone(),
    }
}

fn serial_config_summary(
    config: &SerialSessionConfig,
    labels: &TerminalSerialControlLabels,
) -> String {
    format!(
        "{} {}{}{} · {}",
        config.baud_rate,
        config.data_bits,
        serial_parity_letter(config.parity),
        config.stop_bits,
        serial_flow_label(config.flow_control, labels)
    )
}

fn serial_parity_letter(parity: SerialParity) -> &'static str {
    match parity {
        SerialParity::None => "N",
        SerialParity::Odd => "O",
        SerialParity::Even => "E",
    }
}

fn serial_flow_label(
    flow_control: SerialFlowControl,
    labels: &TerminalSerialControlLabels,
) -> &str {
    match flow_control {
        SerialFlowControl::None => labels.flow_none.as_str(),
        SerialFlowControl::Software => labels.flow_software.as_str(),
        SerialFlowControl::Hardware => labels.flow_hardware.as_str(),
    }
}

fn serial_send_mode_label(send_mode: SerialSendMode, labels: &TerminalSerialControlLabels) -> &str {
    match send_mode {
        SerialSendMode::Text => labels.text_mode.as_str(),
        SerialSendMode::Hex => labels.hex_mode.as_str(),
    }
}

fn serial_display_mode_label(
    display_mode: SerialDisplayMode,
    labels: &TerminalSerialControlLabels,
) -> &str {
    match display_mode {
        SerialDisplayMode::Text => labels.text_mode.as_str(),
        SerialDisplayMode::Hex => labels.hex_mode.as_str(),
        SerialDisplayMode::Mixed => labels.mixed_mode.as_str(),
    }
}

fn serial_line_ending_label(
    line_ending: SerialLineEnding,
    labels: &TerminalSerialControlLabels,
) -> &str {
    match line_ending {
        SerialLineEnding::Lf => labels.line_ending_lf.as_str(),
        SerialLineEnding::CrLf => labels.line_ending_crlf.as_str(),
        SerialLineEnding::Cr => labels.line_ending_cr.as_str(),
        SerialLineEnding::None => labels.line_ending_none.as_str(),
    }
}

fn serial_color_alpha(rgb_color: u32, alpha: u8) -> u32 {
    (rgb_color << 8) | u32::from(alpha)
}

impl TerminalPane {
    pub(super) fn render_snapshot_for_smooth_scroll(
        &mut self,
    ) -> (TerminalSnapshot, gpui::Pixels, usize) {
        let snapshot = self.displayed_snapshot().clone();
        let viewport_rows = snapshot.rows;
        if self.long_line_view_active() {
            return (snapshot, px(0.0), self.snapshot.rows);
        }
        if !self.settings.smooth_scroll || self.command_folding.deferred {
            return (snapshot, px(0.0), viewport_rows);
        }

        let line_height = self.metrics.line_height_f32();
        if line_height <= f32::EPSILON {
            return (snapshot, px(0.0), viewport_rows);
        }

        let visual_display_offset = self.smooth_scroll_display_offset();
        let base_display_offset = visual_display_offset.ceil() as usize;
        let y_offset = px((visual_display_offset - base_display_offset as f32) * line_height);
        let needs_overscan = f32::from(y_offset).abs() > f32::EPSILON;
        if base_display_offset == snapshot.display_offset && !needs_overscan {
            return (snapshot, px(0.0), viewport_rows);
        }

        // Absolute visual positioning lets repeated wheel events accumulate without requiring
        // one overscan row per pending line. Only the fractional leading row needs clipping.
        let requested_rows = viewport_rows.saturating_add(usize::from(needs_overscan));
        if self.folding_active() {
            if let Some(cached) = &self.smooth_scroll_snapshot_cache
                && cached.source_generation == self.snapshot.generation
                && cached.display_offset == base_display_offset
                && cached.rows == requested_rows
            {
                return (cached.snapshot.clone(), y_offset, viewport_rows);
            }
            return if let Some(snapshot) = self.folded_snapshot(base_display_offset, requested_rows)
            {
                self.smooth_scroll_snapshot_cache = Some(SmoothScrollSnapshotCache {
                    source_generation: self.snapshot.generation,
                    display_offset: base_display_offset,
                    rows: requested_rows,
                    snapshot: snapshot.clone(),
                });
                (snapshot, y_offset, viewport_rows)
            } else {
                self.snapshot_dirty = true;
                self.clear_smooth_scroll_remainder();
                (snapshot, px(0.0), viewport_rows)
            };
        }
        let Some(animated_snapshot) =
            self.smooth_scroll_overscan_snapshot(base_display_offset, requested_rows)
        else {
            return (snapshot, px(0.0), viewport_rows);
        };
        (animated_snapshot, y_offset, viewport_rows)
    }

    fn smooth_scroll_overscan_snapshot(
        &mut self,
        display_offset: usize,
        rows: usize,
    ) -> Option<TerminalSnapshot> {
        if let Some(cached) = &self.smooth_scroll_snapshot_cache
            && cached.source_generation == self.snapshot.generation
            && cached.display_offset == display_offset
            && cached.rows == rows
        {
            return Some(cached.snapshot.clone());
        }
        let snapshot_started = self.preferences.show_performance_overlay.then(Instant::now);
        let terminal = self.try_render_session()?;
        let mut snapshot = terminal.snapshot_with_display_offset(
            display_offset,
            rows,
            Some(
                self.smooth_scroll_snapshot_cache
                    .as_ref()
                    .map_or(&self.snapshot, |cached| &cached.snapshot),
            ),
        );
        drop(terminal);
        // Preserve `line_id` across smooth-scroll overscan frames and `self.snapshot` so
        // `TerminalLayoutCache` and `TerminalTextRunCache` stay warm while scrolling.
        if let Some(cached) = &self.smooth_scroll_snapshot_cache {
            reconcile_snapshot_line_ids_from_sources(
                &mut snapshot,
                &[&self.snapshot, &cached.snapshot],
                &mut self.next_snapshot_line_id,
            );
        } else {
            reconcile_snapshot_line_ids_from_sources(
                &mut snapshot,
                &[&self.snapshot],
                &mut self.next_snapshot_line_id,
            );
        }
        snapshot.reuse_unchanged_rows_from(&self.snapshot);
        if let Some(snapshot_started) = snapshot_started {
            // Count only cache misses because cached overscan snapshots do not rebuild terminal
            // rows and therefore do not represent smooth-scroll snapshot work.
            self.render_stats.scroll_snapshot_micros = snapshot_started
                .elapsed()
                .as_micros()
                .min(u128::from(u64::MAX))
                as u64;
            self.render_stats.scroll_snapshot_count =
                self.render_stats.scroll_snapshot_count.saturating_add(1);
        }
        self.smooth_scroll_snapshot_cache = Some(SmoothScrollSnapshotCache {
            source_generation: self.snapshot.generation,
            display_offset,
            rows,
            snapshot: snapshot.clone(),
        });
        Some(snapshot)
    }

    fn set_terminal_context_submenu(
        &mut self,
        submenu: Option<TerminalContextSubmenu>,
        cx: &mut Context<Self>,
    ) {
        if let Some(menu) = self.context_menu.as_mut()
            && menu.active_submenu != submenu
        {
            menu.active_submenu = submenu;
            cx.notify();
        }
    }

    fn render_terminal_context_menu(
        &self,
        menu: TerminalContextMenu,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let origin = self.bounds.map(|bounds| bounds.origin).unwrap_or_default();
        // Preserve the pointer as the anchor. GPUI fits the measured menu to the
        // window; pre-clamping an estimated height makes it flip a second time.
        let position = origin + point(px(menu.x), px(menu.y));
        let open_link_label = self.preferences.command_selection_labels.open_link.clone();
        let copy_label = self.preferences.command_selection_labels.copy.clone();
        let copy_redacted_label = self
            .preferences
            .command_selection_labels
            .copy_redacted
            .clone();
        let copy_command_label = self
            .preferences
            .command_selection_labels
            .copy_command
            .clone();
        let send_to_ai_label = self.preferences.command_selection_labels.send_to_ai.clone();
        let fill_command_bar_label = self
            .preferences
            .command_selection_labels
            .fill_command_bar
            .clone();
        let insert_selection_label = self
            .preferences
            .command_selection_labels
            .insert_selection_into_command
            .clone();
        let replace_command_label = self
            .preferences
            .command_selection_labels
            .replace_command_with_selection
            .clone();
        let find_label = self.preferences.command_selection_labels.find.clone();
        let manage_triggers_label = self
            .preferences
            .command_selection_labels
            .manage_triggers
            .clone();
        let select_command_label = self
            .preferences
            .command_selection_labels
            .select_command
            .clone();
        let previous_command_label = self
            .preferences
            .command_selection_labels
            .previous_command
            .clone();
        let next_command_label = self
            .preferences
            .command_selection_labels
            .next_command
            .clone();
        let clear_screen_label = self
            .preferences
            .command_selection_labels
            .clear_screen
            .clone();
        let clear_screen_shortcut = self
            .preferences
            .command_selection_labels
            .clear_screen_shortcut
            .clone();
        let paste_label = self.preferences.paste_labels.paste.clone();
        let command_mark_id = menu.command_mark_id.clone();
        let has_command_mark = command_mark_id.is_some();
        let has_command_text = self.command_mark_has_command_text(command_mark_id.as_deref());
        let previous_reference_line = menu.reference_line;
        let next_reference_line = menu.reference_line;
        let select_command_mark_id = command_mark_id.clone();
        let copy_command_mark_id = command_mark_id;
        let fold_action = menu.command_mark_id.as_deref().and_then(|id| {
            let collapsed = self.command_fold_state(id)?;
            let labels = &self.preferences.command_selection_labels;
            let label = if collapsed {
                &labels.expand_output
            } else {
                &labels.collapse_output
            };
            Some((id.to_string(), label.clone()))
        });
        let insert_target = menu.target;
        let replace_target = menu.target;
        let tokens = &self.theme.tokens;
        let menu_visible =
            self.context_menu_presence.phase() == oxideterm_gpui_ui::motion::ExitPhase::Visible;
        let mut submenu_overlay: Option<AnyElement> = None;
        let mut clamped_main_position: Option<gpui::Point<gpui::Pixels>> = None;
        let popup = if menu.command_copy {
            self.render_command_copy_menu(menu.command_mark_id.as_deref(), cx)
                .on_mouse_down_out(cx.listener(Self::dismiss_command_mark_outside))
        } else if let Some(trigger) = menu.trigger.as_ref() {
            let trigger_menu_width = oxideterm_gpui_ui::estimate_menu_width(
                tokens,
                TERMINAL_CONTEXT_MENU_WIDTH,
                360.0,
                true,
                trigger.labels.iter().map(|label| label.as_str()),
            );
            context_menu_event_boundary(
                context_menu_content(tokens)
                    .w(px(trigger_menu_width))
                    .children(trigger.labels.iter().enumerate().map(|(index, label)| {
                        self.render_terminal_context_menu_item(
                            "lucide/zap.svg",
                            label.to_string(),
                            !menu_visible,
                            move |this, _, _, cx| {
                                this.request_interactive_trigger_menu_item(index, cx)
                            },
                            cx,
                        )
                    })),
            )
        } else if menu.serial_transfer_menu {
            self.render_serial_transfer_menu(cx)
        } else if menu.encoding_menu {
            self.render_encoding_menu(cx)
        } else {
            let (free_type_insert_selection_available, free_type_replace_command_available) =
                self.free_type_context_command_edit_availability(&menu);
            let (telnet_line_endings, can_open_shell_ide) = self.try_render_session()
                .map(|session| (session.telnet_line_endings(), self.can_open_shell_ide_for(&session)))
                .unwrap_or_default();
            let labels = &self.preferences.command_selection_labels;
            let long_line_label = labels.long_line_view.clone();
            let copy_edit_label = labels.copy_edit_submenu.clone();
            let commands_label = labels.commands_submenu.clone();
            let session_view_label = labels.session_view_submenu.clone();
            let has_link = menu.link.is_some();

            let mut label_rows: Vec<(&str, Option<&str>)> = vec![
                (copy_label.as_str(), None),
                (paste_label.as_str(), None),
                (&labels.select_all, labels.select_all_shortcut.as_deref()),
                (copy_edit_label.as_str(), None),
                (send_to_ai_label.as_str(), None),
                (find_label.as_str(), None),
                (commands_label.as_str(), None),
                (session_view_label.as_str(), None),
                (
                    clear_screen_label.as_str(),
                    clear_screen_shortcut.as_deref(),
                ),
            ];
            if has_link {
                label_rows.push((open_link_label.as_str(), None));
            }
            let menu_width = oxideterm_gpui_ui::estimate_menu_width_with_shortcuts(
                tokens,
                TERMINAL_CONTEXT_MENU_WIDTH,
                320.0,
                true,
                label_rows,
            );

            let viewport = window.viewport_size();
            let vw = f32::from(viewport.width);
            let vh = f32::from(viewport.height);
            let margin = 8.0;
            let rh = context_menu_item_height_estimate(tokens);
            let sep = context_menu_separator_height_estimate(tokens);
            let main_row_count = if has_link { 10 } else { 9 };
            let main_sep_count = if has_link { 3 } else { 2 };
            let main_height = (main_row_count as f32 * rh
                + main_sep_count as f32 * sep
                + 2.0 * tokens.metrics.ui_menu_padding)
                .min((vh - 2.0 * margin).max(1.0));
            let main_placement = clamp_context_menu_position(
                f32::from(position.x),
                f32::from(position.y),
                vw,
                vh,
                menu_width,
                main_height,
                margin,
            );
            clamped_main_position = Some(point(px(main_placement.x), px(main_placement.y)));

            let link_offset = if has_link { rh + sep } else { 0.0 };
            let active_submenu = menu.active_submenu;

            if menu_visible && let Some(kind) = active_submenu {
                let trigger_offset_y = tokens.metrics.ui_menu_padding
                    + link_offset
                    + match kind {
                        TerminalContextSubmenu::CopyEdit => 3.0 * rh,
                        TerminalContextSubmenu::Commands => 4.0 * rh + sep + 2.0 * rh,
                        TerminalContextSubmenu::SessionView => 4.0 * rh + sep + 3.0 * rh,
                    };

                let (sub_width, sub_row_count, sub_sep_count, sub_content) = match kind {
                    TerminalContextSubmenu::CopyEdit => {
                        let sub_labels: Vec<(&str, Option<&str>)> = vec![
                            (copy_redacted_label.as_str(), None),
                            (&labels.copy_all, labels.copy_all_shortcut.as_deref()),
                            (copy_command_label.as_str(), None),
                            (self.preferences.paste_labels.edit_title.as_str(), None),
                            (insert_selection_label.as_str(), None),
                            (replace_command_label.as_str(), None),
                            (fill_command_bar_label.as_str(), None),
                        ];
                        let w = oxideterm_gpui_ui::estimate_menu_width_with_shortcuts(
                            tokens, 212.0, 340.0, true, sub_labels,
                        )
                        .min((vw - 2.0 * margin).max(1.0));
                        let el = context_menu_sub_content(tokens)
                            .w(px(w))
                            .child(self.render_terminal_context_menu_item(
                                "lucide/shield.svg",
                                copy_redacted_label,
                                !menu.has_selection,
                                |this, _, _, cx| {
                                    this.dismiss_terminal_context_menu(cx);
                                    this.copy_redacted_selection_to_clipboard_if_present(cx);
                                },
                                cx,
                            ))
                            .child(self.render_terminal_context_menu_item_with_shortcut(
                                "lucide/copy.svg",
                                labels.copy_all.clone(),
                                labels.copy_all_shortcut.clone(),
                                false,
                                |this, _, _, cx| {
                                    this.dismiss_terminal_context_menu(cx);
                                    this.copy_all(cx);
                                },
                                cx,
                            ))
                            .child(self.render_terminal_context_menu_item(
                                "lucide/terminal.svg",
                                copy_command_label,
                                !has_command_text,
                                move |this, _event, _window, cx| {
                                    this.dismiss_terminal_context_menu(cx);
                                    this.copy_command_mark_command_to_clipboard(
                                        copy_command_mark_id.as_deref(),
                                        cx,
                                    );
                                },
                                cx,
                            ))
                            .child(context_menu_separator(tokens))
                            .child(self.render_terminal_context_menu_item(
                                "lucide/pencil.svg",
                                self.preferences.paste_labels.edit_title.clone(),
                                false,
                                |this, _, _, cx| this.edit_clipboard_paste(cx),
                                cx,
                            ))
                            .child(self.render_terminal_context_menu_item(
                                "lucide/corner-down-left.svg",
                                insert_selection_label,
                                !free_type_insert_selection_available,
                                move |this, _event, _window, cx| {
                                    this.dismiss_terminal_context_menu(cx);
                                    this.insert_selection_into_free_type_command_from_context_menu(
                                        insert_target,
                                        false,
                                        cx,
                                    );
                                },
                                cx,
                            ))
                            .child(self.render_terminal_context_menu_item(
                                "lucide/refresh-cw.svg",
                                replace_command_label,
                                !free_type_replace_command_available,
                                move |this, _event, _window, cx| {
                                    this.dismiss_terminal_context_menu(cx);
                                    this.insert_selection_into_free_type_command_from_context_menu(
                                        replace_target,
                                        true,
                                        cx,
                                    );
                                },
                                cx,
                            ))
                            .child(self.render_terminal_context_menu_item(
                                "lucide/terminal.svg",
                                fill_command_bar_label,
                                !menu.has_selection,
                                |this, _event, _window, cx| {
                                    this.request_context_action(
                                        TerminalContextAction::FillCommandBarFromSelection,
                                        true,
                                        cx,
                                    );
                                },
                                cx,
                            ));
                        (w, 7usize, 1usize, el)
                    }
                    TerminalContextSubmenu::Commands => {
                        let mut sub_labels: Vec<(&str, Option<&str>)> = vec![
                            (select_command_label.as_str(), None),
                            (previous_command_label.as_str(), None),
                            (next_command_label.as_str(), None),
                        ];
                        if let Some((_, fold_label)) = fold_action.as_ref() {
                            sub_labels.push((fold_label.as_str(), None));
                        }
                        let w = oxideterm_gpui_ui::estimate_menu_width_with_shortcuts(
                            tokens, 196.0, 320.0, true, sub_labels,
                        )
                        .min((vw - 2.0 * margin).max(1.0));
                        let row_count = 3 + usize::from(fold_action.is_some());
                        let el = context_menu_sub_content(tokens)
                            .w(px(w))
                            .child(self.render_terminal_context_menu_item(
                                "lucide/check-square.svg",
                                select_command_label,
                                !has_command_mark,
                                move |this, _event, _window, cx| {
                                    this.dismiss_terminal_context_menu(cx);
                                    this.select_command_mark_by_id(
                                        select_command_mark_id.clone(),
                                        cx,
                                    );
                                },
                                cx,
                            ))
                            .when_some(fold_action.clone(), |sub_el, (id, label)| {
                                sub_el.child(self.render_terminal_context_menu_item(
                                    "lucide/layers.svg",
                                    label,
                                    false,
                                    move |this, _, _, cx| {
                                        this.dismiss_terminal_context_menu(cx);
                                        this.toggle_command_fold(&id, cx);
                                    },
                                    cx,
                                ))
                            })
                            .child(context_menu_separator(tokens))
                            .child(self.render_terminal_context_menu_item(
                                "lucide/arrow-up.svg",
                                previous_command_label,
                                !menu.has_previous_command,
                                move |this, _event, _window, cx| {
                                    this.dismiss_terminal_context_menu(cx);
                                    this.jump_to_command_mark_from_context_menu(
                                        previous_reference_line,
                                        TerminalCommandNavigationDirection::Previous,
                                        cx,
                                    );
                                },
                                cx,
                            ))
                            .child(self.render_terminal_context_menu_item(
                                "lucide/arrow-down.svg",
                                next_command_label,
                                !menu.has_next_command,
                                move |this, _event, _window, cx| {
                                    this.dismiss_terminal_context_menu(cx);
                                    this.jump_to_command_mark_from_context_menu(
                                        next_reference_line,
                                        TerminalCommandNavigationDirection::Next,
                                        cx,
                                    );
                                },
                                cx,
                            ));
                        (w, row_count, 1usize, el)
                    }
                    TerminalContextSubmenu::SessionView => {
                        let toggle_command_bar_label = self
                            .preferences
                            .command_selection_labels
                            .toggle_command_bar
                            .clone();
                        let save_output_label = self
                            .preferences
                            .command_selection_labels
                            .save_output_to_file
                            .clone();
                        let mut sub_labels: Vec<String> = vec![
                            long_line_label.clone(),
                            toggle_command_bar_label.clone(),
                            save_output_label.clone(),
                            manage_triggers_label.clone(),
                        ];
                        let mut row_count = 4usize;
                        let mut sep_count = 0usize;
                        if can_open_shell_ide {
                            sub_labels
                                .push(self.preferences.command_selection_labels.shell_ide.clone());
                            row_count += 1;
                        }
                        if self.kitty_file_transmission.is_some() {
                            sub_labels.push(
                                self.preferences
                                    .kitty_file_transmission_labels
                                    .title
                                    .clone(),
                            );
                            row_count += 1;
                        }
                        if !self.plugin_text_actions.is_empty() {
                            sep_count += 1;
                            for action in &self.plugin_text_actions {
                                sub_labels.push(action.label.clone());
                                row_count += 1;
                            }
                        }
                        if let Some(options) = telnet_line_endings {
                            let serial_labels = &self.preferences.serial_control_labels;
                            sep_count += 1;
                            sub_labels.push(format!(
                                "{}: {}",
                                serial_labels.line_ending,
                                serial_line_ending_label(options.input, serial_labels)
                            ));
                            sub_labels.push(format!(
                                "{}: {}",
                                serial_labels.output_line_ending,
                                serial_line_ending_label(options.output, serial_labels)
                            ));
                            row_count += 2;
                        }
                        let w = oxideterm_gpui_ui::estimate_menu_width(
                            tokens,
                            212.0,
                            340.0,
                            true,
                            sub_labels.iter().map(String::as_str),
                        )
                        .min((vw - 2.0 * margin).max(1.0));
                        let el = context_menu_sub_content(tokens)
                            .w(px(w))
                            .child(self.render_terminal_context_menu_item(
                                if self.long_line_view_enabled() {
                                    "lucide/check.svg"
                                } else {
                                    "lucide/arrow-left-right.svg"
                                },
                                long_line_label,
                                false,
                                |this, _, _, cx| {
                                    this.toggle_long_line_view(cx);
                                    this.dismiss_terminal_context_menu(cx);
                                },
                                cx,
                            ))
                            .child(self.render_terminal_context_menu_item(
                                if self.preferences.command_bar_enabled {
                                    "lucide/check.svg"
                                } else {
                                    "lucide/layout-list.svg"
                                },
                                toggle_command_bar_label,
                                false,
                                |this, _event, _window, cx| {
                                    this.request_context_action(
                                        TerminalContextAction::ToggleCommandBar,
                                        false,
                                        cx,
                                    );
                                },
                                cx,
                            ))
                            .child(self.render_terminal_context_menu_item(
                                "lucide/save.svg",
                                save_output_label,
                                false,
                                |this, _event, _window, cx| {
                                    this.request_context_action(
                                        TerminalContextAction::SaveOutputToFile,
                                        false,
                                        cx,
                                    );
                                },
                                cx,
                            ))
                            .child(self.render_terminal_context_menu_item(
                                "lucide/zap.svg",
                                manage_triggers_label,
                                false,
                                |this, _event, _window, cx| {
                                    this.request_context_action(
                                        TerminalContextAction::OpenSessionTriggers,
                                        false,
                                        cx,
                                    );
                                },
                                cx,
                            ))
                            .when(can_open_shell_ide, |sub_el| {
                                sub_el.child(self.render_terminal_context_menu_item(
                                    "lucide/code-2.svg",
                                    self.preferences.command_selection_labels.shell_ide.clone(),
                                    self.terminal_exited,
                                    |this, _, _, cx| {
                                        this.request_context_action(
                                            TerminalContextAction::ConvertToShellIde,
                                            false,
                                            cx,
                                        )
                                    },
                                    cx,
                                ))
                            })
                            .when(self.kitty_file_transmission.is_some(), |sub_el| {
                                sub_el.child(self.render_terminal_context_menu_item(
                                    "lucide/upload.svg",
                                    self.preferences
                                        .kitty_file_transmission_labels
                                        .title
                                        .clone(),
                                    self.terminal_exited,
                                    |this, _, _, cx| {
                                        this.dismiss_terminal_context_menu(cx);
                                        if !this.terminal_exited {
                                            this.kitty_file_transmission_prompt = this
                                                .kitty_file_transmission
                                                .as_ref()
                                                .and_then(
                                                    KittyFileTransmissionControl::authorization_prompt,
                                                );
                                            cx.notify();
                                        }
                                    },
                                    cx,
                                ))
                            })
                            .when(!self.plugin_text_actions.is_empty(), |sub_el| {
                                sub_el.child(context_menu_separator(tokens)).children(
                                    self.plugin_text_actions.iter().cloned().map(|action| {
                                        self.render_terminal_context_menu_item(
                                            "lucide/puzzle.svg",
                                            action.label.clone(),
                                            !menu.has_selection,
                                            move |this, _, _, cx| {
                                                this.request_plugin_text_action(action.clone(), cx);
                                            },
                                            cx,
                                        )
                                    }),
                                )
                            })
                            .when_some(telnet_line_endings, |sub_el, options| {
                                let serial_labels = &self.preferences.serial_control_labels;
                                sub_el.child(context_menu_separator(tokens)).children(
                                    [
                                        (false, &serial_labels.line_ending, options.input),
                                        (true, &serial_labels.output_line_ending, options.output),
                                    ]
                                    .into_iter()
                                    .map(|(output, label, value)| {
                                        self.render_terminal_context_menu_item(
                                            "lucide/corner-down-left.svg",
                                            format!(
                                                "{}: {}",
                                                label,
                                                serial_line_ending_label(value, serial_labels)
                                            ),
                                            false,
                                            move |this, _, _, cx| {
                                                this.cycle_telnet_line_ending(output, cx)
                                            },
                                            cx,
                                        )
                                    }),
                                )
                            });
                        (w, row_count, sep_count, el)
                    }
                };

                let sub_height = (sub_row_count as f32 * rh
                    + sub_sep_count as f32 * sep
                    + 2.0 * tokens.metrics.ui_menu_padding)
                    .min((vh - 2.0 * margin).max(1.0));
                let sub_pos = place_context_submenu(
                    main_placement,
                    menu_width,
                    trigger_offset_y,
                    sub_width,
                    sub_height,
                    vw,
                    vh,
                    margin,
                );
                submenu_overlay = Some(
                    anchored()
                        .anchor(Anchor::TopLeft)
                        .position(point(px(sub_pos.x), px(sub_pos.y)))
                        .position_mode(AnchoredPositionMode::Window)
                        .child(overlay_content_boundary(context_menu_event_boundary(
                            sub_content,
                        )))
                        .into_any_element(),
                );
            }

            let wrap_clear_submenu = |id: &'static str, item: AnyElement, cx: &mut Context<Self>| {
                div()
                    .id(id)
                    .w_full()
                    .on_hover(cx.listener(|this, inside: &bool, _window, cx| {
                        if *inside {
                            this.set_terminal_context_submenu(None, cx);
                        }
                    }))
                    .child(item)
            };

terminal_menu::MenuBody {
link:menu.link.clone().map(|link|{
                        let item = self.render_terminal_context_menu_item(
                            "lucide/external-link.svg",
                            open_link_label.clone(),
                            false,
                            move |this, _, _, cx| {
                                this.dismiss_terminal_context_menu(cx);
                                this.activate_terminal_link(&link, cx);
                            },
                            cx,
                        );
wrap_clear_submenu("terminal-menu-open-link",item,cx).into_any_element()}),
copy:wrap_clear_submenu(
                        "terminal-menu-copy",
                        self.render_terminal_context_menu_item(
                            "lucide/copy.svg",
                            copy_label,
                            !menu.has_selection,
                            |this, _event, _window, cx| {
                                this.copy_selection_from_context_menu(cx);
                            },
                            cx,
                        ),
                        cx,
                    ).into_any_element(),paste:wrap_clear_submenu(
                        "terminal-menu-paste",
                        self.render_terminal_context_menu_item(
                            "lucide/file-text.svg",
                            paste_label,
                            false,
                            |this, _event, _window, cx| {
                                this.dismiss_terminal_context_menu(cx);
                                this.paste_from_clipboard(cx);
                            },
                            cx,
                        ),
                        cx,
                    ).into_any_element(),select_all:wrap_clear_submenu(
                        "terminal-menu-select-all",
                        self.render_terminal_context_menu_item_with_shortcut(
                            "lucide/check-square.svg",
                            labels.select_all.clone(),
                            labels.select_all_shortcut.clone(),
                            false,
                            |this, _, _, cx| {
                                this.dismiss_terminal_context_menu(cx);
                                this.select_all(cx);
                            },
                            cx,
                        ),
                        cx,
                    ).into_any_element(),
edit:Some(self.render_terminal_context_submenu_trigger(
                        "terminal-menu-sub-copy-edit",
                        "lucide/pencil.svg",
                        copy_edit_label,
                        TerminalContextSubmenu::CopyEdit,
                        active_submenu == Some(TerminalContextSubmenu::CopyEdit),
                        cx,
                    ).into_any_element()),ai:Some(wrap_clear_submenu(
                        "terminal-menu-send-ai",
                        self.render_terminal_context_menu_item(
                            "lucide/sparkles.svg",
                            send_to_ai_label,
                            !menu.has_selection,
                            |this, _event, _window, cx| {
                                this.request_context_action(
                                    TerminalContextAction::SendSelectionToAi,
                                    true,
                                    cx,
                                );
                            },
                            cx,
                        ),
                        cx,
                    ).into_any_element()),find:wrap_clear_submenu(
                        "terminal-menu-find",
                        self.render_terminal_context_menu_item(
                            "lucide/search.svg",
                            find_label,
                            false,
                            |this, _event, _window, cx| {
                                this.request_context_action(
                                    TerminalContextAction::OpenSearch,
                                    false,
                                    cx,
                                );
                            },
                            cx,
                        ),
                        cx,
                    ).into_any_element(),commands:Some(self.render_terminal_context_submenu_trigger(
                        "terminal-menu-sub-commands",
                        "lucide/layers.svg",
                        commands_label,
                        TerminalContextSubmenu::Commands,
                        active_submenu == Some(TerminalContextSubmenu::Commands),
                        cx,
                    ).into_any_element()),session:Some(self.render_terminal_context_submenu_trigger(
                        "terminal-menu-sub-session-view",
                        "lucide/settings.svg",
                        session_view_label,
                        TerminalContextSubmenu::SessionView,
                        active_submenu == Some(TerminalContextSubmenu::SessionView),
                        cx,
                    ).into_any_element()),clear:wrap_clear_submenu(
                        "terminal-menu-clear",
                        self.render_terminal_context_menu_item_with_shortcut(
                            "lucide/rotate-ccw.svg",
                            clear_screen_label,
                            clear_screen_shortcut,
                            false,
                            |this, _event, _window, cx| {
                                this.dismiss_terminal_context_menu(cx);
                                this.clear_buffer(cx);
                            },
                            cx,
                        ),
                        cx,
                    ).into_any_element()
}.render(tokens,menu_width)
        }
        .debug_selector(|| "terminal-context-menu".into());

        let main_anchor = clamped_main_position.unwrap_or(position);
        terminal_menu::portal(
            tokens,
            main_anchor,
            popup,
            submenu_overlay,
            menu_visible,
            Self::dismiss_terminal_context_menu,
            cx,
        )
    }

    fn render_terminal_context_submenu_trigger(
        &self,
        id: &'static str,
        icon_path: &'static str,
        label: String,
        submenu: TerminalContextSubmenu,
        open: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tokens = &self.theme.tokens;
        let exiting =
            self.context_menu_presence.phase() == oxideterm_gpui_ui::motion::ExitPhase::Exiting;
        terminal_menu::submenu_trigger(
            tokens,
            id,
            icon_path,
            label,
            open,
            exiting,
            move |this, cx| this.set_terminal_context_submenu(Some(submenu), cx),
            cx,
        )
    }

    fn render_serial_transfer_menu(&self, cx: &mut Context<Self>) -> gpui::Div {
        let tokens = &self.theme.tokens;
        let modem_labels = self.preferences.modem_labels.clone();
        let menu_width = oxideterm_gpui_ui::estimate_menu_width(
            tokens,
            TERMINAL_CONTEXT_MENU_WIDTH,
            340.0,
            true,
            [
                modem_labels.xmodem_upload.as_str(),
                modem_labels.xmodem_receive.as_str(),
                modem_labels.ymodem_upload.as_str(),
                modem_labels.ymodem_receive.as_str(),
                modem_labels.zmodem_upload.as_str(),
                modem_labels.zmodem_receive.as_str(),
                modem_labels.kermit_upload.as_str(),
                modem_labels.kermit_receive.as_str(),
            ],
        );
        context_menu_event_boundary(
            context_menu_content(tokens)
                .w(px(menu_width))
                .child(self.render_terminal_modem_context_menu_item(
                    modem_labels.xmodem_upload,
                    DetectedModemProtocol::Xmodem,
                    ModemTransferDirection::Upload,
                    cx,
                ))
                .child(self.render_terminal_modem_context_menu_item(
                    modem_labels.xmodem_receive,
                    DetectedModemProtocol::Xmodem,
                    ModemTransferDirection::Download,
                    cx,
                ))
                .child(self.render_terminal_modem_context_menu_item(
                    modem_labels.ymodem_upload,
                    DetectedModemProtocol::Ymodem,
                    ModemTransferDirection::Upload,
                    cx,
                ))
                .child(self.render_terminal_modem_context_menu_item(
                    modem_labels.ymodem_receive,
                    DetectedModemProtocol::Ymodem,
                    ModemTransferDirection::Download,
                    cx,
                ))
                .child(self.render_terminal_modem_context_menu_item(
                    modem_labels.zmodem_upload,
                    DetectedModemProtocol::Zmodem,
                    ModemTransferDirection::Upload,
                    cx,
                ))
                .child(self.render_terminal_modem_context_menu_item(
                    modem_labels.zmodem_receive,
                    DetectedModemProtocol::Zmodem,
                    ModemTransferDirection::Download,
                    cx,
                ))
                .child(self.render_terminal_modem_context_menu_item(
                    modem_labels.kermit_upload,
                    DetectedModemProtocol::Kermit,
                    ModemTransferDirection::Upload,
                    cx,
                ))
                .child(self.render_terminal_modem_context_menu_item(
                    modem_labels.kermit_receive,
                    DetectedModemProtocol::Kermit,
                    ModemTransferDirection::Download,
                    cx,
                )),
        )
    }

    fn render_encoding_menu(&self, cx: &mut Context<Self>) -> gpui::Div {
        let tokens = &self.theme.tokens;
        let menu_width = oxideterm_gpui_ui::estimate_menu_width(
            tokens,
            180.0,
            260.0,
            true,
            TERMINAL_ENCODINGS
                .iter()
                .map(|encoding| encoding.display_name()),
        );
        context_menu_event_boundary(
            context_menu_content(tokens).w(px(menu_width)).children(
                TERMINAL_ENCODINGS
                    .iter()
                    .copied()
                    .map(|encoding| self.render_terminal_encoding_menu_item(encoding, cx)),
            ),
        )
    }

    fn render_terminal_encoding_menu_item(
        &self,
        encoding: TerminalEncoding,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let disabled =
            self.context_menu_presence.phase() == oxideterm_gpui_ui::motion::ExitPhase::Exiting;
        let checked = self.preferences.terminal_encoding == encoding;
        let item = context_menu_radio_item(
            &self.theme.tokens,
            encoding.display_name(),
            checked,
            disabled,
        )
        .w_full();

        context_menu_action(
            item,
            disabled,
            false,
            cx.listener(move |this, _event, window, cx| {
                window.prevent_default();
                this.dismiss_terminal_context_menu(cx);
                this.set_session_encoding(encoding, cx);
                cx.stop_propagation();
            }),
        )
        .into_any_element()
    }

    fn render_login_progress(
        &self,
        notice: &oxideterm_terminal::login::Notice,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use oxideterm_gpui_ui::button::{ButtonTone, button};
        let tokens = &self.theme.tokens;
        let modern = tokens.is_modern_shell();
        let id = notice.id;
        let mut bar = div()
            .max_w(relative(1.0))
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .rounded(px(if modern {
                tokens.radii.modern_toast()
            } else {
                tokens.radii.md
            }))
            .when(modern, |bar| bar.clip_rounded())
            .border_1()
            .border_color(if modern {
                oxideterm_gpui_ui::surface::modern_popover_border_color(tokens)
            } else {
                rgb(tokens.ui.border)
            })
            .bg(rgb(tokens.ui.bg_elevated))
            .shadow(oxideterm_gpui_ui::surface::theme_overlay_shadow(tokens))
            .px(px(if modern { 12.0 } else { 8.0 }))
            .py(px(if modern { 8.0 } else { 8.0 }))
            .text_size(px(tokens.metrics.ui_text_sm))
            .text_color(rgb(tokens.ui.text))
            .child(notice.message.clone());
        if let Some(credential) = &notice.credential {
            bar = bar.child(
                button(
                    tokens,
                    notice
                        .i18n
                        .t("ssh.login_actions.confirm")
                        .replace("{{name}}", &credential.label),
                    ButtonTone::Primary,
                )
                .id(SharedString::from(format!("login-confirm-{id}")))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.login_confirmation(id).is_some() {
                        cx.emit(TerminalPaneEvent::LoginCredentialRequested(id));
                    }
                    cx.stop_propagation();
                })),
            );
        }
        let dismiss = if notice.active() {
            self.preferences.paste_labels.cancel.clone()
        } else {
            notice.i18n.t("ssh.login_actions.dismiss")
        };
        bar.child(
            button(tokens, dismiss, ButtonTone::Secondary)
                .id("login-cancel")
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.login_notice.as_ref().is_some_and(|n| n.id == id)
                        && let Some(n) = this.login_notice.take()
                    {
                        n.cancel();
                        cx.notify();
                    }
                    cx.stop_propagation();
                })),
        )
        .into_any_element()
    }

    fn render_modem_progress_overlay(
        &self,
        transfer: ModemProgressState,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tokens = &self.theme.tokens;
        let modern = tokens.is_modern_shell();
        let status_text = transfer
            .total_text
            .as_ref()
            .map(|total| format!("{} / {}", transfer.transferred_text, total))
            .unwrap_or_else(|| transfer.transferred_text.clone());
        let cancel_hover_bg = if modern {
            oxideterm_gpui_ui::control_soft_hover_color(tokens)
        } else {
            rgb(tokens.ui.bg_hover)
        };

        div()
            .absolute()
            .right(px(tokens.spacing.three))
            .bottom(px(tokens.spacing.three))
            .w(px(320.0))
            .rounded(px(if modern {
                tokens.radii.modern_toast()
            } else {
                tokens.radii.md
            }))
            .when(modern, |card| card.clip_rounded())
            .border_1()
            .border_color(if modern {
                oxideterm_gpui_ui::surface::modern_popover_border_color(tokens)
            } else {
                rgb(tokens.ui.border)
            })
            .bg(rgba((tokens.ui.bg_elevated << 8) | 0xf2))
            .p(px(if modern { 14.0 } else { tokens.spacing.three }))
            .shadow(oxideterm_gpui_ui::surface::theme_overlay_shadow(tokens))
            .child(
                div()
                    .flex()
                    .items_start()
                    .justify_between()
                    .gap(px(tokens.spacing.three))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .child(
                                div()
                                    .text_size(px(tokens.metrics.ui_text_sm))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(tokens.ui.text))
                                    .child(self.preferences.modem_labels.binary_transfer.clone()),
                            )
                            .when_some(transfer.file_name, |content, file_name| {
                                content.child(
                                    div()
                                        .mt(px(tokens.spacing.one))
                                        .truncate()
                                        .text_size(px(tokens.metrics.ui_text_xs))
                                        .text_color(rgb(tokens.ui.text_muted))
                                        .child(file_name),
                                )
                            })
                            .child(
                                div()
                                    .mt(px(tokens.spacing.one))
                                    .font_features(oxideterm_gpui_ui::tabular_nums_features())
                                    .text_size(px(tokens.metrics.ui_text_xs))
                                    .text_color(rgb(tokens.ui.text_muted))
                                    .child(status_text),
                            ),
                    )
                    .child(
                        div()
                            .flex_none()
                            .cursor_pointer()
                            .rounded(px(if modern {
                                tokens
                                    .radii
                                    .modern_capsule(tokens.metrics.ui_button_sm_height)
                            } else {
                                tokens.radii.sm
                            }))
                            .border_1()
                            .border_color(if modern {
                                oxideterm_gpui_ui::control_border_color(tokens)
                            } else {
                                rgb(tokens.ui.border)
                            })
                            .when(modern, |btn| {
                                btn.bg(oxideterm_gpui_ui::control_soft_fill_color(tokens))
                            })
                            .px(px(tokens.metrics.ui_button_sm_padding_x))
                            .h(px(tokens.metrics.ui_button_sm_height))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(tokens.metrics.ui_text_xs))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(tokens.ui.text))
                            .hover(move |button| button.bg(cancel_hover_bg))
                            .child(self.preferences.paste_labels.cancel.clone())
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _event, _window, cx| {
                                    this.cancel_active_modem_transfer(cx);
                                    cx.stop_propagation();
                                }),
                            ),
                    ),
            )
            .child(
                progress(tokens, transfer.percent, transfer.percent.is_none())
                    .mt(px(tokens.spacing.three)),
            )
            .into_any_element()
    }

    fn render_terminal_context_menu_item_with_shortcut(
        &self,
        icon_path: &'static str,
        label: String,
        shortcut: Option<String>,
        disabled: bool,
        listener: impl Fn(&mut Self, &MouseDownEvent, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let disabled = disabled
            || self.context_menu_presence.phase() == oxideterm_gpui_ui::motion::ExitPhase::Exiting;
        let item = if let Some(shortcut) = shortcut {
            context_menu_item_with_icon_and_shortcut(
                &self.theme.tokens,
                icon_path,
                label,
                context_menu_shortcut(&self.theme.tokens, shortcut),
                false,
                disabled,
            )
        } else {
            context_menu_item_with_icon(&self.theme.tokens, icon_path, label, false, disabled)
        }
        .w_full();

        context_menu_action(
            item,
            disabled,
            false,
            cx.listener(move |this, event, window, cx| {
                window.prevent_default();
                listener(this, event, window, cx);
                cx.stop_propagation();
                cx.notify();
            }),
        )
        .into_any_element()
    }

    fn render_terminal_context_menu_item(
        &self,
        icon_path: &'static str,
        label: String,
        disabled: bool,
        listener: impl Fn(&mut Self, &MouseDownEvent, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let disabled = disabled
            || self.context_menu_presence.phase() == oxideterm_gpui_ui::motion::ExitPhase::Exiting;
        let item =
            context_menu_item_with_icon(&self.theme.tokens, icon_path, label, false, disabled)
                .w_full();

        context_menu_action(
            item,
            disabled,
            false,
            cx.listener(move |this, event, window, cx| {
                window.prevent_default();
                listener(this, event, window, cx);
                cx.stop_propagation();
                cx.notify();
            }),
        )
        .into_any_element()
    }

    fn render_terminal_modem_context_menu_item(
        &self,
        label: String,
        protocol: DetectedModemProtocol,
        direction: ModemTransferDirection,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let icon_path = match direction {
            ModemTransferDirection::Upload => "lucide/upload.svg",
            ModemTransferDirection::Download => "lucide/download.svg",
        };
        self.render_terminal_context_menu_item(
            icon_path,
            label,
            false,
            move |this, _event, _window, cx| {
                this.dismiss_terminal_context_menu(cx);
                this.start_manual_modem_transfer(protocol, direction, cx);
            },
            cx,
        )
    }

    fn copy_selection_from_context_menu(&mut self, cx: &mut Context<Self>) {
        self.dismiss_terminal_context_menu(cx);
        let _copied = self.copy_selection_to_clipboard_if_present(cx);
    }

    pub(super) fn request_plugin_text_action(
        &mut self,
        action: super::TerminalPluginTextAction,
        cx: &mut Context<Self>,
    ) {
        let Some(text) = self.selected_text_snapshot() else {
            return;
        };
        self.pending_plugin_text = Some((action, zeroize::Zeroizing::new(text)));
        self.request_context_action(super::TerminalContextAction::PluginTextTool, false, cx);
    }

    pub(super) fn request_context_action(
        &mut self,
        action: TerminalContextAction,
        requires_selection: bool,
        cx: &mut Context<Self>,
    ) {
        self.dismiss_terminal_context_menu(cx);
        if requires_selection && !self.has_selection() {
            return;
        }
        // Workspace owns AI and command-bar behavior; the terminal only records
        // the user's menu intent and lets the active-pane owner consume it.
        self.context_action_requested = Some(action);
        cx.emit(TerminalPaneEvent::ContextActionRequested);
        cx.notify();
    }

    pub(super) fn dismiss_terminal_context_menu(&mut self, cx: &mut Context<Self>) {
        if self.context_menu.is_none() {
            return;
        }
        let Some(generation) = self.context_menu_presence.begin_exit() else {
            return;
        };
        let delay = oxideterm_gpui_ui::motion::exit_settle_duration(
            &self.theme.tokens,
            oxideterm_gpui_ui::motion::MotionDuration::Micro,
        );
        cx.spawn(async move |weak, cx| {
            cx.background_executor().timer(delay).await;
            let _ = weak.update(cx, |this, cx| {
                if this.context_menu_presence.finish_exit(generation) {
                    this.context_menu = None;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn selected_command_mark(&self) -> Option<&TerminalCommandMark> {
        let selected_id = self.selected_command_mark_id.as_deref()?;
        let snapshot = self.painted_viewport().0;
        let window = self.physical_mark_window(snapshot);
        self.marks_overlapping(window.clone()).find(|mark| {
            mark.command_id == selected_id
                && self.command_header_visible(mark)
                && self.selectable_command_mark_end_line(mark) >= window.start
        })
    }

    fn render_terminal_performance_overlay(&self, cx: &mut Context<Self>) -> AnyElement {
        let stats = self.render_stats;
        let tokens = self.theme.tokens;
        let labels = &self.preferences.performance_overlay_labels;
        let scrollback_lines = self.displayed_snapshot().scrollback_lines;
        let frame_micros = stats
            .snapshot_micros
            .saturating_add(stats.layout_micros)
            .saturating_add(stats.paint_micros);
        let tier_color = stats.tier.semantic_color(&tokens);
        let tier_label = stats.tier.localized_label(labels).to_string();
        let backend_label = performance_backend_label(self.session_kind(), labels).to_string();
        let frame_color = performance_frame_color(frame_micros, &tokens);
        let cache_color = performance_cache_color(
            stats.layout_cache_hit_percent,
            stats.layout_micros > 0 || stats.paint_micros > 0,
            &tokens,
        );
        let pending_color = performance_pending_color(stats.pending_bytes, &tokens);
        let memory_color = performance_memory_color(stats.memory_bytes, &tokens);
        let memory_display = if stats.memory_bytes == 0 {
            "—".to_string()
        } else {
            format_perf_byte_size(stats.memory_bytes)
        };

        if !self.performance_overlay_expanded {
            let expand_label = labels.expand.clone();
            return div()
                .id("terminal-perf-overlay-pill")
                .flex()
                .items_center()
                .gap(px(8.0))
                .px(px(9.0))
                .py(px(4.0))
                .rounded(px(tokens.radii.md))
                .border_1()
                .border_color(rgb(tokens.ui.border))
                .bg(rgba((tokens.ui.bg_elevated << 8) | 0xeb))
                .hover(|pill| pill.bg(rgba((tokens.ui.bg_hover << 8) | 0xf2)))
                .shadow(oxideterm_gpui_ui::surface::theme_overlay_shadow(&tokens))
                .cursor_pointer()
                .text_size(px(11.0))
                .line_height(px(15.0))
                .font_features(oxideterm_gpui_ui::tabular_nums_features())
                .role(gpui::Role::Button)
                .aria_label(expand_label.clone())
                .aria_expanded(false)
                .tooltip(move |_, cx| {
                    oxideterm_gpui_ui::tooltip::tooltip_view(tokens, expand_label.clone(), None, cx)
                })
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _event, window, cx| {
                        window.prevent_default();
                        cx.stop_propagation();
                        this.performance_overlay_expanded = true;
                        cx.notify();
                    }),
                )
                .on_mouse_down(MouseButton::Right, |_event, _window, cx: &mut App| {
                    cx.stop_propagation();
                })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(5.0))
                        .child(div().size(px(6.0)).rounded(px(999.0)).bg(rgb(tier_color)))
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(tier_color))
                                .child(tier_label),
                        )
                        .child(
                            div()
                                .px(px(4.0))
                                .py(px(1.0))
                                .rounded(px(tokens.radii.sm))
                                .bg(rgb(tokens.ui.bg_sunken))
                                .text_size(px(10.0))
                                .text_color(rgb(tokens.ui.text_secondary))
                                .child(backend_label),
                        ),
                )
                .child(div().w(px(1.0)).h(px(11.0)).bg(rgb(tokens.ui.divider)))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .child(
                            div()
                                .text_color(rgb(tokens.ui.text_muted))
                                .child(labels.frame.clone()),
                        )
                        .child(
                            div()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(frame_color))
                                .child(format_perf_duration_micros(frame_micros)),
                        ),
                )
                .child(div().text_color(rgb(tokens.ui.divider)).child("·"))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .child(
                            div()
                                .text_color(rgb(tokens.ui.text_muted))
                                .child(labels.cache_hit.clone()),
                        )
                        .child(
                            div()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(cache_color))
                                .child(format!("{}%", stats.layout_cache_hit_percent)),
                        ),
                )
                .child(div().text_color(rgb(tokens.ui.divider)).child("·"))
                .child(
                    div()
                        .text_color(rgb(tokens.ui.text_secondary))
                        .child(format!("{}/s", stats.writes_per_sec)),
                )
                .child(div().text_color(rgb(tokens.ui.divider)).child("·"))
                .child(div().text_color(rgb(memory_color)).child(memory_display))
                .child(div().text_color(rgb(tokens.ui.divider)).child("·"))
                .child(
                    div()
                        .text_color(rgb(tokens.ui.text_secondary))
                        .child(format!(
                            "{} {}",
                            format_perf_count(scrollback_lines),
                            labels.lines_unit
                        )),
                )
                .when(stats.pending_bytes > 0, |pill| {
                    pill.child(div().text_color(rgb(tokens.ui.divider)).child("·"))
                        .child(
                            div()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(pending_color))
                                .child(format_perf_byte_size(stats.pending_bytes)),
                        )
                })
                .child(
                    gpui::svg()
                        .path("lucide/chevron-right.svg")
                        .size(px(12.0))
                        .text_color(rgb(tokens.ui.text_muted)),
                )
                .into_any_element();
        }

        let copy_label = labels.copy.clone();
        let collapse_label = labels.collapse.clone();
        let cache_ratio = (f32::from(stats.layout_cache_hit_percent) / 100.0).clamp(0.0, 1.0);
        let p50_color = performance_latency_color(stats.input_latency_p50_micros, &tokens);
        let p95_color = performance_latency_color(stats.input_latency_p95_micros, &tokens);
        let p99_color = performance_latency_color(stats.input_latency_p99_micros, &tokens);
        let has_scroll = stats.scroll_snapshot_micros > 0 || stats.scroll_snapshot_count > 0;
        let has_search = stats.search_micros > 0;
        let has_image = stats.image_prepare_micros > 0;

        let copy_button = icon_button(
            &tokens,
            gpui::svg()
                .path("lucide/copy.svg")
                .size(px(12.0))
                .text_color(rgb(tokens.ui.text_muted))
                .into_any_element(),
            IconButtonOptions::opaque_toolbar(20.0, ButtonRadius::Sm),
        )
        .id("terminal-perf-overlay-copy")
        .flex_none()
        .role(gpui::Role::Button)
        .aria_label(copy_label.clone())
        .tooltip(move |_, cx| {
            oxideterm_gpui_ui::tooltip::tooltip_view(tokens, copy_label.clone(), None, cx)
        })
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _event, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
                this.copy_performance_overlay_snapshot(cx);
            }),
        );

        let collapse_button = icon_button(
            &tokens,
            gpui::svg()
                .path("lucide/chevron-down.svg")
                .size(px(13.0))
                .text_color(rgb(tokens.ui.text_muted))
                .into_any_element(),
            IconButtonOptions::opaque_toolbar(20.0, ButtonRadius::Sm),
        )
        .id("terminal-perf-overlay-collapse")
        .flex_none()
        .role(gpui::Role::Button)
        .aria_label(collapse_label.clone())
        .aria_expanded(true)
        .tooltip(move |_, cx| {
            oxideterm_gpui_ui::tooltip::tooltip_view(tokens, collapse_label.clone(), None, cx)
        })
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _event, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
                this.performance_overlay_expanded = false;
                cx.notify();
            }),
        );

        div()
            .id("terminal-perf-overlay-card")
            .w(px(284.0))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .p(px(10.0))
            .rounded(px(tokens.radii.md))
            .border_1()
            .border_color(rgb(tokens.ui.border))
            .bg(rgba((tokens.ui.bg_elevated << 8) | 0xf2))
            .shadow(oxideterm_gpui_ui::surface::theme_overlay_shadow(&tokens))
            .text_size(px(11.0))
            .line_height(px(15.0))
            .font_features(oxideterm_gpui_ui::tabular_nums_features())
            .on_mouse_down(MouseButton::Left, |_event, _window, cx: &mut App| {
                cx.stop_propagation();
            })
            .on_mouse_down(MouseButton::Right, |_event, _window, cx: &mut App| {
                cx.stop_propagation();
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .pb(px(6.0))
                    .border_b_1()
                    .border_color(rgb(tokens.ui.divider))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .cursor_pointer()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _event, window, cx| {
                                    window.prevent_default();
                                    cx.stop_propagation();
                                    this.performance_overlay_expanded = false;
                                    cx.notify();
                                }),
                            )
                            .child(div().size(px(7.0)).rounded(px(999.0)).bg(rgb(tier_color)))
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(tier_color))
                                    .child(tier_label),
                            )
                            .child(
                                div()
                                    .px(px(5.0))
                                    .py(px(1.0))
                                    .rounded(px(tokens.radii.sm))
                                    .bg(rgb(tokens.ui.bg_sunken))
                                    .text_size(px(10.0))
                                    .text_color(rgb(tokens.ui.text_secondary))
                                    .child(backend_label),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(2.0))
                            .child(copy_button)
                            .child(collapse_button),
                    ),
            )
            // Render pipeline section
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(5.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(performance_section_title(&labels.section_render, &tokens))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .child(
                                        div()
                                            .text_size(px(10.0))
                                            .text_color(rgb(tokens.ui.text_muted))
                                            .child(labels.frame.clone()),
                                    )
                                    .child(
                                        div()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(frame_color))
                                            .child(format_perf_duration_micros(frame_micros)),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(3.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .text_size(px(10.0))
                                    .child(
                                        div()
                                            .text_color(rgb(tokens.ui.text_muted))
                                            .child(labels.cache_hit.clone()),
                                    )
                                    .child(
                                        div()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(rgb(cache_color))
                                            .child(format!("{}%", stats.layout_cache_hit_percent)),
                                    ),
                            )
                            .child(
                                div()
                                    .h(px(3.0))
                                    .w_full()
                                    .rounded(px(999.0))
                                    .bg(rgb(tokens.ui.bg_sunken))
                                    .overflow_hidden()
                                    .child(
                                        div()
                                            .h_full()
                                            .w(relative(cache_ratio))
                                            .rounded(px(999.0))
                                            .bg(rgb(cache_color)),
                                    ),
                            ),
                    )
                    .child(performance_metric_pair(
                        (
                            &labels.snapshot,
                            format_perf_duration_micros(stats.snapshot_micros),
                            tokens.ui.text,
                        ),
                        (
                            &labels.layout,
                            format_perf_duration_micros(stats.layout_micros),
                            tokens.ui.text,
                        ),
                        &tokens,
                    ))
                    .child(performance_metric_pair(
                        (
                            &labels.paint,
                            format_perf_duration_micros(stats.paint_micros),
                            tokens.ui.text,
                        ),
                        (&labels.memory, memory_display, memory_color),
                        &tokens,
                    ))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_size(px(10.0))
                                    .text_color(rgb(tokens.ui.text_muted))
                                    .child(labels.scrollback.clone()),
                            )
                            .child(div().text_color(rgb(tokens.ui.text)).child(format!(
                                "{} {}",
                                format_perf_count(scrollback_lines),
                                labels.lines_unit
                            ))),
                    ),
            )
            .child(div().h(px(1.0)).w_full().bg(rgb(tokens.ui.divider)))
            // Input latency percentiles
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(5.0))
                    .child(performance_section_title(&labels.section_input, &tokens))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .child(performance_latency_tile(
                                "P50",
                                format_perf_optional_duration(stats.input_latency_p50_micros),
                                p50_color,
                                &tokens,
                            ))
                            .child(performance_latency_tile(
                                "P95",
                                format_perf_optional_duration(stats.input_latency_p95_micros),
                                p95_color,
                                &tokens,
                            ))
                            .child(performance_latency_tile(
                                "P99",
                                format_perf_optional_duration(stats.input_latency_p99_micros),
                                p99_color,
                                &tokens,
                            )),
                    ),
            )
            .child(div().h(px(1.0)).w_full().bg(rgb(tokens.ui.divider)))
            // I/O and drain section
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(performance_section_title(&labels.section_io, &tokens))
                    .child(performance_metric_pair(
                        (
                            &labels.writes_per_sec,
                            format!("{}/s", stats.writes_per_sec),
                            tokens.ui.text,
                        ),
                        (
                            &labels.pending,
                            format_perf_byte_size(stats.pending_bytes),
                            pending_color,
                        ),
                        &tokens,
                    ))
                    .child(performance_metric_pair(
                        (
                            &labels.drained,
                            format_perf_byte_size(stats.drained_bytes),
                            tokens.ui.text,
                        ),
                        (
                            &labels.max_chunk,
                            format_perf_byte_size(stats.max_data_chunk_bytes),
                            tokens.ui.text,
                        ),
                        &tokens,
                    ))
                    .child(performance_metric_pair(
                        (
                            &labels.drain,
                            format_perf_duration_micros(stats.drain_micros),
                            tokens.ui.text,
                        ),
                        (
                            &labels.drain_p95,
                            format_perf_duration_micros(stats.drain_p95_micros),
                            tokens.ui.text,
                        ),
                        &tokens,
                    ))
                    .child(performance_metric_pair(
                        (
                            &labels.processing,
                            format_perf_duration_micros(stats.output_processing_micros),
                            tokens.ui.text,
                        ),
                        (
                            &labels.lock_wait,
                            format_perf_duration_micros(stats.terminal_lock_wait_micros),
                            if stats.terminal_lock_wait_micros >= 2_000 {
                                tokens.ui.warning
                            } else {
                                tokens.ui.text
                            },
                        ),
                        &tokens,
                    )),
            )
            .child(div().h(px(1.0)).w_full().bg(rgb(tokens.ui.divider)))
            // Auxiliary activity timings
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(performance_section_title(&labels.section_activity, &tokens))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_size(px(10.0))
                                    .text_color(rgb(tokens.ui.text_muted))
                                    .child(labels.scroll_snapshot.clone()),
                            )
                            .child(
                                div()
                                    .text_color(rgb(if has_scroll {
                                        tokens.ui.text
                                    } else {
                                        tokens.ui.text_muted
                                    }))
                                    .child(format!(
                                        "{} (#{})",
                                        format_perf_duration_micros(stats.scroll_snapshot_micros),
                                        stats.scroll_snapshot_count
                                    )),
                            ),
                    )
                    .child(performance_metric_pair(
                        (
                            &labels.search,
                            format_perf_duration_micros(stats.search_micros),
                            if has_search {
                                tokens.ui.text
                            } else {
                                tokens.ui.text_muted
                            },
                        ),
                        (
                            &labels.image_prepare,
                            format_perf_duration_micros(stats.image_prepare_micros),
                            if has_image {
                                tokens.ui.text
                            } else {
                                tokens.ui.text_muted
                            },
                        ),
                        &tokens,
                    )),
            )
            .into_any_element()
    }

    fn copy_performance_overlay_snapshot(&self, cx: &mut Context<Self>) {
        let stats = self.render_stats;
        let labels = &self.preferences.performance_overlay_labels;
        let scrollback_lines = self.displayed_snapshot().scrollback_lines;
        let summary = format_performance_overlay_snapshot(
            self.session_kind(),
            &stats,
            scrollback_lines,
            labels,
        );
        cx.write_to_clipboard(ClipboardItem::new_string(summary));
        if let Some(sink) = &self.preferences.notice_sink {
            sink(TerminalNotice {
                title: labels.copied.clone(),
                description: None,
                variant: TerminalNoticeVariant::Success,
                progress: None,
                status_text: None,
            });
        }
    }

    fn render_command_mark_actions(
        &self,
        mark: &TerminalCommandMark,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let action_top = self.command_mark_action_top(mark);
        let start = self.mark_start(mark);
        let labels = &self.preferences.command_selection_labels;
        let can_copy = mark.can_copy_output() || mark.copyable_command().is_some();
        let fold_state = self.command_fold_state(&mark.command_id);
        let tokens = &self.theme.tokens;
        let theme = tokens.ui;
        let modern = tokens.is_modern_shell();
        let pill_radius = if modern {
            tokens.radii.modern_capsule(26.0)
        } else {
            tokens.radii.md
        };
        let border_color = if modern {
            oxideterm_gpui_ui::modern_popover_border_color(tokens)
        } else {
            rgba((theme.border_strong << 8) | if theme.is_light() { 0xb8 } else { 0xd8 })
        };
        let divider_color = oxideterm_gpui_ui::hairline_divider_color(tokens, false);
        let bg = rgba((theme.bg_elevated << 8) | if theme.is_light() { 0xf2 } else { 0xeb });
        let divider = || div().w(px(1.0)).h(px(12.0)).mx(px(1.0)).bg(divider_color);

        div()
            .absolute()
            .top(px(action_top))
            .right(px(10.0))
            .max_w(relative(0.95))
            .h(px(26.0))
            .p(px(2.0))
            .flex()
            .items_center()
            .gap(px(2.0))
            .rounded(px(pill_radius))
            .border_1()
            .border_color(border_color)
            .bg(bg)
            .when(oxideterm_gpui_ui::modal::backdrop_blur_allowed(), |bar| {
                bar.backdrop_blur(px(10.0))
            })
            .shadow(oxideterm_gpui_ui::theme_overlay_shadow(tokens))
            .child(self.render_command_navigation_button(
                "command-previous",
                "lucide/arrow-up.svg",
                &labels.previous_command,
                self.previous_command_mark_id_before_line(start),
                cx,
            ))
            .child(self.render_command_navigation_button(
                "command-next",
                "lucide/arrow-down.svg",
                &labels.next_command,
                self.next_command_mark_id_after_line(start),
                cx,
            ))
            .when(can_copy, |actions| actions.child(divider()))
            .when_some(fold_state, |actions, collapsed| {
                let id = mark.command_id.clone();
                let label = if collapsed {
                    self.preferences.i18n.t("terminal.command_selection.expand")
                } else {
                    self.preferences
                        .i18n
                        .t("terminal.command_selection.collapse")
                };
                actions
                    .child(
                        self.render_command_mark_button(label, collapsed)
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, window, cx| {
                                    window.prevent_default();
                                    cx.stop_propagation();
                                    this.toggle_command_fold(&id, cx);
                                }),
                            ),
                    )
                    .child(divider())
            })
            .when(can_copy, |actions| {
                actions.child(self.render_command_copy_button(mark, cx))
            })
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
    }

    fn render_command_navigation_button(
        &self,
        id: &'static str,
        icon: &'static str,
        label: &str,
        target: Option<String>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tokens = self.theme.tokens;
        let label = label.to_owned();
        icon_button(
            &tokens,
            gpui::svg()
                .path(icon)
                .size(px(12.0))
                .text_color(rgb(tokens.ui.text_muted))
                .into_any_element(),
            IconButtonOptions {
                disabled: target.is_none(),
                ..IconButtonOptions::opaque_toolbar(20.0, ButtonRadius::Sm)
            },
        )
        .debug_selector(|| id.into())
        .id(id)
        .flex_none()
        .role(gpui::Role::Button)
        .aria_label(label.clone())
        .tooltip(move |_, cx| {
            oxideterm_gpui_ui::tooltip::tooltip_view(tokens, label.clone(), None, cx)
        })
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
                if let Some(id) = &target {
                    this.jump_to_command_mark(id.clone(), cx);
                }
            }),
        )
        .into_any_element()
    }

    fn render_command_copy_button(
        &self,
        mark: &TerminalCommandMark,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let labels = &self.preferences.command_selection_labels;
        let tokens = &self.theme.tokens;
        let theme = tokens.ui;
        let modern = tokens.is_modern_shell();
        let inner_radius = if modern {
            tokens.radii.modern_capsule(20.0)
        } else {
            tokens.radii.sm
        };
        let output_id = mark.command_id.clone();
        let menu_id = mark.command_id.clone();
        let feedback = self
            .mark_window
            .copy_feedback
            .as_ref()
            .map(|(status, _)| *status);
        let (icon, title, feedback_color) = match feedback {
            Some(CommandCopyFeedback::Copied) => {
                ("lucide/check.svg", &labels.copied, Some(theme.success))
            }
            Some(CommandCopyFeedback::NoOutput) => (
                "lucide/minus.svg",
                &labels.no_output,
                Some(theme.text_muted),
            ),
            Some(CommandCopyFeedback::Failed) => (
                "lucide/alert-circle.svg",
                &labels.copy_failed,
                Some(theme.error),
            ),
            None if !mark.can_copy_output() => ("lucide/copy.svg", &labels.copy_command, None),
            None => ("lucide/copy.svg", &labels.copy_title, None),
        };
        let hover = if modern {
            oxideterm_gpui_ui::control_soft_hover_color(tokens)
        } else {
            rgb(theme.bg_hover)
        };
        let divider_color = oxideterm_gpui_ui::hairline_divider_color(tokens, false);
        let copy = div()
            .debug_selector(|| "command-copy-output".into())
            .id("command-copy-output")
            .role(gpui::Role::Button)
            .aria_label(title.clone())
            .min_w(px(0.0))
            .h_full()
            .px(px(7.0))
            .rounded_l(px(inner_radius))
            .flex()
            .items_center()
            .gap(px(4.5))
            .cursor_pointer()
            .whitespace_nowrap()
            .text_size(px(11.0))
            .font_weight(gpui::FontWeight::MEDIUM)
            .text_color(rgb(feedback_color.unwrap_or(theme.text)))
            .hover(move |button| button.bg(hover))
            .child(
                gpui::svg()
                    .path(icon)
                    .size(px(11.5))
                    .text_color(rgb(feedback_color.unwrap_or(theme.text_muted))),
            )
            .child(div().truncate().child(labels.copy.clone()))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                    let part = if this
                        .mark_by_id(&output_id)
                        .is_some_and(|m| m.can_copy_output())
                    {
                        CommandBlockCopy::Output
                    } else {
                        CommandBlockCopy::Command
                    };
                    this.copy_command_block(&output_id, part, false, cx);
                }),
            );
        let options = div()
            .debug_selector(|| "command-copy-options".into())
            .id("command-copy-options")
            .flex_none()
            .role(gpui::Role::Button)
            .aria_label(labels.copy_options.clone())
            .aria_expanded(
                self.context_menu
                    .as_ref()
                    .is_some_and(|menu| menu.command_copy),
            )
            .h_full()
            .w(px(20.0))
            .rounded_r(px(inner_radius))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(move |button| button.bg(hover))
            .border_l_1()
            .border_color(divider_color)
            .child(
                gpui::svg()
                    .path("lucide/chevron-down.svg")
                    .size(px(11.5))
                    .text_color(rgb(theme.text_muted)),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                    window.focus(&this.focus_handle, cx);
                    this.open_terminal_context_menu(event, cx);
                    if let Some(menu) = &mut this.context_menu {
                        // The chip may sit above or below the block. Its pointer
                        // row does not identify the command the user selected.
                        menu.command_copy = true;
                        menu.command_mark_id = Some(menu_id.clone());
                    }
                }),
            );
        div()
            .h_full()
            .min_w(px(0.0))
            .flex()
            .items_center()
            .child(copy)
            .child(options)
    }

    fn render_command_copy_menu(&self, id: Option<&str>, cx: &mut Context<Self>) -> gpui::Div {
        let tokens = &self.theme.tokens;
        let labels = &self.preferences.command_selection_labels;
        let mark = self.command_copy_target(id);
        let has_command = mark
            .and_then(TerminalCommandMark::copyable_command)
            .is_some();
        let items = [
            (
                CommandBlockCopy::Command,
                "lucide/terminal.svg",
                &labels.copy_command,
            ),
            (
                CommandBlockCopy::Output,
                "lucide/copy.svg",
                &labels.copy_title,
            ),
            (
                CommandBlockCopy::CommandAndOutput,
                "lucide/file-text.svg",
                &labels.copy_command_and_output,
            ),
        ];
        let width = oxideterm_gpui_ui::estimate_menu_width(
            tokens,
            TERMINAL_CONTEXT_MENU_WIDTH,
            360.,
            true,
            items.iter().map(|(_, _, label)| label.as_str()),
        );
        context_menu_event_boundary(context_menu_content(tokens).w(px(width)).children(
            items.into_iter().map(|(part, icon, label)| {
                let id = id.map(str::to_owned);
                self.render_terminal_context_menu_item(
                    icon,
                    label.clone(),
                    mark.is_none_or(|m| part != CommandBlockCopy::Command && !m.can_copy_output())
                        || (part != CommandBlockCopy::Output && !has_command),
                    move |this, _, _, cx| {
                        this.dismiss_terminal_context_menu(cx);
                        if let Some(id) = id.as_deref() {
                            this.copy_command_block(id, part, false, cx);
                        }
                    },
                    cx,
                )
            }),
        ))
    }

    fn render_command_mark_button(&self, label: String, collapsed: bool) -> gpui::Div {
        let tokens = &self.theme.tokens;
        let theme = tokens.ui;
        let modern = tokens.is_modern_shell();
        let inner_radius = if modern {
            tokens.radii.modern_capsule(20.0)
        } else {
            tokens.radii.sm
        };
        let hover = if modern {
            oxideterm_gpui_ui::control_soft_hover_color(tokens)
        } else {
            rgb(theme.bg_hover)
        };
        div()
            .h_full()
            .min_w(px(0.0))
            .px(px(7.0))
            .rounded(px(inner_radius))
            .flex()
            .items_center()
            .gap(px(4.0))
            .cursor_pointer()
            .whitespace_nowrap()
            .text_size(px(11.0))
            .font_weight(gpui::FontWeight::MEDIUM)
            .text_color(rgb(theme.text))
            .hover(move |button| button.bg(hover))
            .child(
                gpui::svg()
                    .path(if collapsed {
                        "lucide/chevron-down.svg"
                    } else {
                        "lucide/chevron-up.svg"
                    })
                    .size(px(11.5))
                    .text_color(rgb(theme.text_muted)),
            )
            .child(div().truncate().child(label))
    }

    fn command_mark_action_top(&self, mark: &TerminalCommandMark) -> f32 {
        let Some(bounds) = self.bounds else {
            return 0.0;
        };
        let end_line = self.mark_display_line(self.selectable_command_mark_end_line(mark));
        let (snapshot, y_offset) = self.painted_viewport();
        let viewport_start = snapshot
            .scrollback_lines
            .saturating_sub(snapshot.display_offset);
        let visible_start = self
            .mark_display_line(self.mark_start(mark))
            .max(viewport_start);
        let visible_end =
            end_line.min(viewport_start.saturating_add(snapshot.lines.len().saturating_sub(1)));
        let start_row = visible_start.saturating_sub(viewport_start);
        let end_row = visible_end.saturating_sub(viewport_start);
        let overlay_top = y_offset + start_row as f32 * self.metrics.line_height_f32();
        let overlay_bottom = y_offset + (end_row + 1) as f32 * self.metrics.line_height_f32();
        let actions_height = 22.0;
        let gap = 5.0;
        let viewport_height = f32::from(bounds.size.height);
        let space_above = overlay_top;
        let space_below = viewport_height - overlay_bottom;
        let top = if space_above >= actions_height + gap || space_below < actions_height + gap {
            overlay_top - actions_height - gap
        } else {
            overlay_bottom + gap
        };
        self.effective_padding_insets().top
            + self.terminal_chrome_height()
            + top.clamp(0.0, (viewport_height - actions_height).max(0.0))
    }

    fn command_copy_target(&self, id: Option<&str>) -> Option<&TerminalCommandMark> {
        let id = id?;
        self.selected_command_mark().filter(|mark| {
            !mark.stale && mark.command_id == id && self.command_actions_available(self.render_mode)
        })
    }

    fn copy_command_block(
        &mut self,
        id: &str,
        part: CommandBlockCopy,
        retry: bool,
        cx: &mut Context<Self>,
    ) {
        self.mark_window.pending_copy = None;
        self.mark_window.copy_feedback = None;
        let Some(mark) = self.command_copy_target(Some(id)) else {
            return;
        };
        let status = match self.try_copy_command_block(mark, part, cx) {
            Some(status) => status,
            None if !retry => {
                // Resolve the same ID once more after queued trim/close events.
                self.mark_window.pending_copy = Some((id.to_owned(), part));
                cx.notify();
                return;
            }
            None => CommandCopyFeedback::Failed,
        };
        let timer = cx.spawn(async move |pane, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(1500))
                .await;
            let _ = pane.update(cx, |pane, cx| {
                pane.mark_window.copy_feedback = None;
                cx.notify();
            });
        });
        self.mark_window.copy_feedback = Some((status, timer));
        if !retry {
            cx.notify();
        }
    }

    fn try_copy_command_block(
        &self,
        mark: &TerminalCommandMark,
        part: CommandBlockCopy,
        cx: &mut Context<Self>,
    ) -> Option<CommandCopyFeedback> {
        // Resolve the physical range at click time, including output that
        // arrived or was reflowed while the menu was open.
        let command = if part == CommandBlockCopy::Output {
            None
        } else {
            let Some(command) = mark.copyable_command() else {
                return Some(CommandCopyFeedback::Failed);
            };
            if part == CommandBlockCopy::Command {
                cx.write_to_clipboard(ClipboardItem::new_string(command.to_owned()));
                return Some(CommandCopyFeedback::Copied);
            }
            Some(command)
        };
        let mut adjusted;
        let mark = if self.mark_window.origin != 0 {
            adjusted = mark.clone();
            if !adjusted.trim_history(self.mark_window.origin) {
                return Some(CommandCopyFeedback::Failed);
            }
            &adjusted
        } else {
            mark
        };
        let text = self
            .try_render_session()?
            .try_command_output(mark, command)?;
        if text.is_empty() {
            return Some(CommandCopyFeedback::NoOutput);
        }
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        Some(CommandCopyFeedback::Copied)
    }

    fn render_kitty_file_transmission_confirm(
        &self,
        prompt: KittyFileTransmissionPrompt,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let labels = &self.preferences.kitty_file_transmission_labels;
        let cancel = prompt.clone();
        confirm_dialog(
            &self.theme.tokens,
            ConfirmDialogView {
                variant: ConfirmDialogVariant::Danger,
                title: div().child(labels.title.clone()).into_any_element(),
                description: Some(div().child(labels.description.clone()).into_any_element()),
                cancel_label: div().child(labels.cancel.clone()).into_any_element(),
                confirm_label: div().child(labels.allow.clone()).into_any_element(),
            },
            cx.listener(move |this, _event, _window, cx| {
                this.resolve_kitty_file_transmission(&cancel, false, cx);
                cx.stop_propagation();
            }),
            cx.listener(move |this, _event, _window, cx| {
                this.resolve_kitty_file_transmission(&prompt, true, cx);
                cx.stop_propagation();
            }),
        )
    }

    fn render_drop_fallback_confirm(
        &self,
        prompt: DropFallbackPrompt,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let labels = &self.preferences.drop_fallback_labels;
        let command = prompt.protocol.command_label();
        let title = labels
            .confirm_title
            .replace("{{file}}", &prompt.file_name)
            .replace("{{command}}", command);
        let confirm_label = labels.confirm_action.replace("{{command}}", command);
        let cancel = prompt.clone();
        confirm_dialog(
            &self.theme.tokens,
            ConfirmDialogView {
                variant: ConfirmDialogVariant::Default,
                title: div().child(title).into_any_element(),
                description: Some(
                    div()
                        .child(labels.confirm_description.clone())
                        .into_any_element(),
                ),
                cancel_label: div().child(labels.cancel.clone()).into_any_element(),
                confirm_label: div().child(confirm_label).into_any_element(),
            },
            cx.listener(move |this, _event, _window, cx| {
                this.resolve_drop_fallback_prompt(&cancel, false, cx);
                cx.stop_propagation();
            }),
            cx.listener(move |this, _event, _window, cx| {
                this.resolve_drop_fallback_prompt(&prompt, true, cx);
                cx.stop_propagation();
            }),
        )
    }
}

use oxideterm_gpui_background::background_layer as terminal_background_layer;

fn performance_backend_label(
    kind: TerminalSessionKind,
    labels: &TerminalPerformanceOverlayLabels,
) -> &str {
    match kind {
        TerminalSessionKind::LocalPty => &labels.backend_local,
        TerminalSessionKind::SshPty => &labels.backend_ssh,
        TerminalSessionKind::Telnet => &labels.backend_telnet,
        TerminalSessionKind::Mosh => &labels.backend_mosh,
        TerminalSessionKind::Et => &labels.backend_et,
        TerminalSessionKind::Serial => &labels.backend_serial,
        TerminalSessionKind::Ble => &labels.backend_ble,
        TerminalSessionKind::ContainerExec => &labels.backend_container,
        TerminalSessionKind::SftpConsole => &labels.backend_sftp_console,
    }
}

fn format_perf_duration_micros(micros: u64) -> String {
    if micros < 1_000 {
        format!("{micros} µs")
    } else if micros < 10_000 {
        format!("{:.2} ms", micros as f64 / 1_000.0)
    } else if micros < 100_000 {
        format!("{:.1} ms", micros as f64 / 1_000.0)
    } else if micros < 1_000_000 {
        format!("{:.0} ms", micros as f64 / 1_000.0)
    } else {
        format!("{:.2} s", micros as f64 / 1_000_000.0)
    }
}

fn format_perf_optional_duration(micros: u64) -> String {
    if micros == 0 {
        "—".to_string()
    } else {
        format_perf_duration_micros(micros)
    }
}

fn format_perf_byte_size(bytes: usize) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KiB", bytes as f64 / 1024.0)
    } else {
        format!("{:.2} MiB", bytes as f64 / (1024.0 * 1024.0))
    }
}

fn format_perf_count(value: usize) -> String {
    let digits = value.to_string();
    let len = digits.len();
    if len <= 3 {
        return digits;
    }
    let mut out = String::with_capacity(len + (len - 1) / 3);
    for (idx, ch) in digits.chars().enumerate() {
        if idx > 0 && (len - idx).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

fn performance_frame_color(frame_micros: u64, tokens: &oxideterm_theme::ThemeTokens) -> u32 {
    if frame_micros >= 16_000 {
        tokens.ui.error
    } else if frame_micros >= 8_000 {
        tokens.ui.warning
    } else {
        tokens.ui.text
    }
}

fn performance_latency_color(latency_micros: u64, tokens: &oxideterm_theme::ThemeTokens) -> u32 {
    if latency_micros == 0 {
        tokens.ui.text_muted
    } else if latency_micros >= 50_000 {
        tokens.ui.error
    } else if latency_micros >= 20_000 {
        tokens.ui.warning
    } else {
        tokens.ui.text
    }
}

fn performance_pending_color(pending_bytes: usize, tokens: &oxideterm_theme::ThemeTokens) -> u32 {
    if pending_bytes == 0 {
        tokens.ui.text_muted
    } else if pending_bytes >= 256 * 1024 {
        tokens.ui.error
    } else if pending_bytes >= 64 * 1024 {
        tokens.ui.warning
    } else {
        tokens.ui.text
    }
}

fn performance_memory_color(memory_bytes: usize, tokens: &oxideterm_theme::ThemeTokens) -> u32 {
    if memory_bytes == 0 {
        tokens.ui.text_muted
    } else if memory_bytes >= 256 * 1024 * 1024 {
        tokens.ui.error
    } else if memory_bytes >= 64 * 1024 * 1024 {
        tokens.ui.warning
    } else {
        tokens.ui.text
    }
}

fn performance_cache_color(
    hit_percent: u8,
    has_samples: bool,
    tokens: &oxideterm_theme::ThemeTokens,
) -> u32 {
    if !has_samples && hit_percent == 0 {
        tokens.ui.text_muted
    } else if hit_percent >= 80 {
        tokens.ui.success
    } else if hit_percent >= 50 {
        tokens.ui.warning
    } else {
        tokens.ui.error
    }
}

fn performance_section_title(title: &str, tokens: &oxideterm_theme::ThemeTokens) -> gpui::Div {
    div()
        .text_size(px(10.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(tokens.ui.text_muted))
        .child(title.to_string())
}

fn performance_metric_pair(
    left: (&str, String, u32),
    right: (&str, String, u32),
    tokens: &oxideterm_theme::ThemeTokens,
) -> gpui::Div {
    let metric_cell = |(label, value, color): (&str, String, u32)| {
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(6.0))
            .child(
                div()
                    .truncate()
                    .text_size(px(10.0))
                    .text_color(rgb(tokens.ui.text_muted))
                    .child(label.to_string()),
            )
            .child(div().flex_none().text_color(rgb(color)).child(value))
    };
    div()
        .flex()
        .items_center()
        .gap(px(12.0))
        .child(metric_cell(left))
        .child(metric_cell(right))
}

fn performance_latency_tile(
    label: &'static str,
    value: String,
    color: u32,
    tokens: &oxideterm_theme::ThemeTokens,
) -> gpui::Div {
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(2.0))
        .py(px(4.0))
        .px(px(6.0))
        .rounded(px(tokens.radii.sm))
        .bg(rgb(tokens.ui.bg_sunken))
        .child(
            div()
                .text_size(px(9.5))
                .text_color(rgb(tokens.ui.text_muted))
                .child(label),
        )
        .child(
            div()
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(color))
                .child(value),
        )
}

fn format_performance_overlay_snapshot(
    kind: TerminalSessionKind,
    stats: &TerminalRenderStats,
    scrollback_lines: usize,
    labels: &TerminalPerformanceOverlayLabels,
) -> String {
    let frame_micros = stats
        .snapshot_micros
        .saturating_add(stats.layout_micros)
        .saturating_add(stats.paint_micros);
    format!(
        "[{tier} · {backend}]\n\
         {section_render}: {frame}={frame_val} ({snapshot}={snap_val}, {layout}={layout_val}, {paint}={paint_val}), {cache}={cache_val}%, {memory}={memory_val}, {history}={history_val} {lines_unit}\n\
         {section_input}: P50={p50}, P95={p95}, P99={p99}\n\
         {section_io}: {wps}={wps_val}/s, {pending}={pending_val}, {drained}={drained_val}, {max_chunk}={chunk_val}, {drain}={drain_val} (P95={drain_p95}), {parse}={parse_val}, {lock}={lock_val}\n\
         {section_activity}: {scroll}={scroll_val} (#{scroll_cnt}), {search}={search_val}, {image}={image_val}",
        tier = stats.tier.localized_label(labels),
        backend = performance_backend_label(kind, labels),
        section_render = labels.section_render,
        frame = labels.frame,
        frame_val = format_perf_duration_micros(frame_micros),
        snapshot = labels.snapshot,
        snap_val = format_perf_duration_micros(stats.snapshot_micros),
        layout = labels.layout,
        layout_val = format_perf_duration_micros(stats.layout_micros),
        paint = labels.paint,
        paint_val = format_perf_duration_micros(stats.paint_micros),
        cache = labels.cache_hit,
        cache_val = stats.layout_cache_hit_percent,
        memory = labels.memory,
        memory_val = if stats.memory_bytes == 0 {
            "—".to_string()
        } else {
            format_perf_byte_size(stats.memory_bytes)
        },
        history = labels.scrollback,
        history_val = format_perf_count(scrollback_lines),
        lines_unit = labels.lines_unit,
        section_input = labels.section_input,
        p50 = format_perf_optional_duration(stats.input_latency_p50_micros),
        p95 = format_perf_optional_duration(stats.input_latency_p95_micros),
        p99 = format_perf_optional_duration(stats.input_latency_p99_micros),
        section_io = labels.section_io,
        wps = labels.writes_per_sec,
        wps_val = stats.writes_per_sec,
        pending = labels.pending,
        pending_val = format_perf_byte_size(stats.pending_bytes),
        drained = labels.drained,
        drained_val = format_perf_byte_size(stats.drained_bytes),
        max_chunk = labels.max_chunk,
        chunk_val = format_perf_byte_size(stats.max_data_chunk_bytes),
        drain = labels.drain,
        drain_val = format_perf_duration_micros(stats.drain_micros),
        drain_p95 = format_perf_duration_micros(stats.drain_p95_micros),
        parse = labels.processing,
        parse_val = format_perf_duration_micros(stats.output_processing_micros),
        lock = labels.lock_wait,
        lock_val = format_perf_duration_micros(stats.terminal_lock_wait_micros),
        section_activity = labels.section_activity,
        scroll = labels.scroll_snapshot,
        scroll_val = format_perf_duration_micros(stats.scroll_snapshot_micros),
        scroll_cnt = stats.scroll_snapshot_count,
        search = labels.search,
        search_val = format_perf_duration_micros(stats.search_micros),
        image = labels.image_prepare,
        image_val = format_perf_duration_micros(stats.image_prepare_micros),
    )
}

#[cfg(test)]
mod tests {
    use gpui::{AppContext, IntoElement};
    use std::path::PathBuf;

    use super::external_paths_for_local_terminal;

    struct BackgroundTestView {
        background: crate::TerminalBackgroundPreferences,
        image: std::sync::Arc<gpui::RenderImage>,
    }

    impl gpui::Render for BackgroundTestView {
        fn render(
            &mut self,
            _: &mut gpui::Window,
            _: &mut gpui::Context<Self>,
        ) -> impl gpui::IntoElement {
            oxideterm_gpui_background::background_image_layer(
                self.background.clone(),
                Some(self.image.clone()),
            )
        }
    }

    #[gpui::test]
    fn smooth_scroll_context_refreshes_with_the_source_snapshot(cx: &mut gpui::TestAppContext) {
        let (pane, cx) = cx.add_window_view(|window, cx| {
            super::TerminalPane::new_recording_playback(10, 4, Default::default(), window, cx)
                .unwrap()
        });
        pane.update(cx, |pane, _| {
            let snapshot = {
                let mut terminal = pane.terminal.lock();
                terminal.feed_recording_output(b"'abcdefghijklmnopqrstuvwx'\r\nDONE");
                terminal.snapshot()
            };
            pane.snapshot = pane.stamp_snapshot(snapshot);
            let before = pane.smooth_scroll_overscan_snapshot(0, 5).unwrap();
            assert_eq!(
                before.logical_context_for_row(0).unwrap().text.trim_end(),
                "'abcdefghijklmnopqrstuvwx'"
            );
            let changed_overscan = pane.smooth_scroll_overscan_snapshot(0, 4).unwrap();
            assert!(std::sync::Arc::ptr_eq(
                &before.logical_context[0].text,
                &changed_overscan.logical_context[0].text,
            ));
            let snapshot = {
                let mut terminal = pane.terminal.lock();
                terminal.feed_recording_output(b"\x1b[3;1HZ\x1b[4;1H");
                terminal.snapshot()
            };
            pane.snapshot = pane.stamp_snapshot(snapshot);
            let after = pane.smooth_scroll_overscan_snapshot(0, 4).unwrap();
            assert_eq!(after.lines[0].text(), before.lines[0].text());
            assert_eq!(
                after.logical_context_for_row(0).unwrap().text.trim_end(),
                "'abcdefghijklmnopqrsZuvwx'"
            );
        });
    }

    #[gpui::test]
    fn smooth_scroll_overscan_preserves_line_ids_across_scroll_boundaries(
        cx: &mut gpui::TestAppContext,
    ) {
        let (pane, cx) = cx.add_window_view(|window, cx| {
            super::TerminalPane::new_recording_playback(12, 4, Default::default(), window, cx)
                .unwrap()
        });
        pane.update(cx, |pane, _| {
            let initial = {
                let mut terminal = pane.terminal.lock();
                terminal
                    .feed_recording_output(b"line1\r\nline2\r\nline3\r\nline4\r\nline5\r\nline6");
                terminal.snapshot()
            };
            pane.snapshot = pane.stamp_snapshot(initial);
            let bottom_ids = pane
                .snapshot
                .lines
                .iter()
                .map(|row| row.line_id)
                .collect::<Vec<_>>();
            assert!(bottom_ids.iter().all(|id| *id != 0));

            let overscan = pane.smooth_scroll_overscan_snapshot(1, 5).unwrap();
            assert!(overscan.lines.iter().all(|row| row.line_id != 0));
            assert_eq!(
                overscan
                    .lines
                    .iter()
                    .skip(1)
                    .map(|row| row.line_id)
                    .collect::<Vec<_>>(),
                bottom_ids
            );
            let revealed_id = overscan.lines[0].line_id;

            let scrolled = pane
                .terminal
                .lock()
                .scroll_lines_snapshot_incremental(1, &pane.snapshot);
            let stamped = pane.stamp_snapshot(scrolled);
            assert_eq!(stamped.lines[0].line_id, revealed_id);
            assert_eq!(
                stamped
                    .lines
                    .iter()
                    .skip(1)
                    .map(|row| row.line_id)
                    .collect::<Vec<_>>(),
                bottom_ids[..3]
            );
        });
    }

    #[gpui::test]
    fn scrollbar_drag_continues_across_split_and_releases_outside(cx: &mut gpui::TestAppContext) {
        use gpui::{Modifiers, MouseButton, div, point, prelude::*, px};
        struct Split {
            left: gpui::Entity<super::TerminalPane>,
            right: gpui::Entity<super::TerminalPane>,
        }
        impl gpui::Render for Split {
            fn render(
                &mut self,
                _: &mut gpui::Window,
                _: &mut gpui::Context<Self>,
            ) -> impl IntoElement {
                div()
                    .size_full()
                    .flex()
                    .child(div().w(px(400.0)).h_full().child(self.left.clone()))
                    .child(div().flex_1().h_full().child(self.right.clone()))
            }
        }
        let (split, cx) = cx.add_window_view(|window, cx| Split {
            left: cx.new(|cx| {
                super::TerminalPane::new_recording_playback(40, 24, Default::default(), window, cx)
                    .unwrap()
            }),
            right: cx.new(|cx| {
                super::TerminalPane::new_recording_playback(40, 24, Default::default(), window, cx)
                    .unwrap()
            }),
        });
        let (left, right) =
            split.read_with(cx, |split, _| (split.left.clone(), split.right.clone()));
        cx.simulate_resize(gpui::size(px(800.0), px(400.0)));
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.simulate_next_frame(cx);
        });
        cx.run_until_parked();
        left.update(cx, |pane, cx| {
            pane.flush_pending_pty_resize(pane.pty_resize_generation, cx);
            pane.feed_recording_output(&b"line\r\n".repeat(100), cx);
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let start = left.read_with(cx, |pane, _| {
            let bounds = pane.bounds.unwrap();
            let grid_bottom =
                bounds.origin.y + pane.metrics.line_height * pane.snapshot.rows as f32;
            point(bounds.right() - px(6.0), grid_bottom - px(4.0))
        });
        cx.simulate_mouse_move(start, None, Modifiers::default());
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let initial_offset = left.read_with(cx, |pane, _| {
            assert!(pane.scrollbar_drag.is_some(), "press must grab the source scrollbar: bounds={:?}, rows={}, history={}, start={:?}", pane.bounds, pane.snapshot.rows, pane.snapshot.scrollback_lines, start);
            pane.snapshot.display_offset
        });
        let outside = point(px(500.0), px(40.0));
        cx.simulate_mouse_move(outside, Some(MouseButton::Left), Modifiers::default());
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let offset = left.read_with(cx, |pane, _| {
            assert!(
                pane.snapshot.display_offset > initial_offset,
                "drag must scroll across the split boundary"
            );
            assert!(pane.scrollbar_drag.is_some());
            pane.snapshot.display_offset
        });
        cx.simulate_mouse_up(outside, MouseButton::Left, Modifiers::default());
        cx.update(|window, cx| window.draw(cx).clear(cx));
        left.read_with(cx, |pane, _| assert!(pane.scrollbar_drag.is_none()));
        cx.simulate_mouse_move(point(px(500.0), px(300.0)), None, Modifiers::default());
        left.read_with(cx, |pane, _| {
            assert_eq!(pane.snapshot.display_offset, offset)
        });
        right.read_with(cx, |pane, _| {
            assert_eq!(pane.snapshot.display_offset, 0);
            assert!(!pane.selecting);
            assert!(pane.scrollbar_drag.is_none());
        });
    }

    #[gpui::test]
    fn cursor_trail_start_and_continuation_require_a_visible_active_focus(
        cx: &mut gpui::TestAppContext,
    ) {
        let cx = cx.add_empty_window();
        let focus = cx.update(|window, cx| {
            let focus = cx.focus_handle();
            window.focus(&focus, cx);
            window.activate_window();
            focus
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            assert!(super::cursor_trail_active(&focus, window, cx));
            assert!(!super::cursor_trail_active(&cx.focus_handle(), window, cx));
            cx.set_reduce_motion(true);
            assert!(!super::cursor_trail_active(&focus, window, cx));
            cx.set_reduce_motion(false);
        });
        cx.simulate_visibility_change(gpui::WindowVisibility::Hidden);
        assert!(!cx.update(|window, cx| super::cursor_trail_active(&focus, window, cx)));
        cx.simulate_visibility_change(gpui::WindowVisibility::Visible);
        cx.deactivate_window();
        cx.update(|window, cx| {
            assert!(focus.is_focused(window));
            assert!(!super::cursor_trail_active(&focus, window, cx));
        });
    }

    #[gpui::test]
    fn terminal_background_animation_plays_and_pauses(cx: &mut gpui::TestAppContext) {
        let cx = cx.add_empty_window();
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        assert!(cx.update(|window, _| window.is_window_active()));
        let image = std::sync::Arc::new(gpui::RenderImage::new(vec![
            image::Frame::new(image::RgbaImage::from_pixel(
                1,
                1,
                image::Rgba([0, 0, 255, 255]),
            )),
            image::Frame::new(image::RgbaImage::from_pixel(
                1,
                1,
                image::Rgba([255, 0, 0, 255]),
            )),
        ]));
        let background = crate::TerminalBackgroundPreferences {
            path: "animation.gif".into(),
            opacity: 1.0,
            blur: 0.0,
            fit: crate::TerminalBackgroundFit::Cover,
            alignment: (0.5, 0.5),
            effect: None,
            readability: None,
            limits: Default::default(),
            scene: Default::default(),
            on_failure: None,
        };
        let view = cx.update(|_, cx| {
            cx.new(|_| BackgroundTestView {
                background,
                image: image.clone(),
            })
        });
        for expected_all_frames in [false, true] {
            cx.draw(
                gpui::point(gpui::px(0.0), gpui::px(0.0)),
                gpui::size(gpui::px(64.0), gpui::px(64.0)),
                |_, _| view.clone().into_any_element(),
            );
            assert_eq!(
                cx.update(|window, _| window.has_image_atlas_entry(&image)),
                expected_all_frames
            );
        }
        for reduce_motion in [true, false] {
            if !reduce_motion {
                cx.deactivate_window();
            }
            cx.update(|window, cx| {
                cx.set_reduce_motion(reduce_motion);
                window.drop_image(image.clone()).unwrap();
            });
            for _ in 0..2 {
                cx.draw(
                    gpui::point(gpui::px(0.0), gpui::px(0.0)),
                    gpui::size(gpui::px(64.0), gpui::px(64.0)),
                    |_, _| view.clone().into_any_element(),
                );
                // Both frames reached the atlas while playing; a paused
                // animation must keep painting only its current frame.
                assert!(!cx.update(|window, _| window.has_image_atlas_entry(&image)));
            }
        }
    }

    #[test]
    fn autosuggest_matches_highlight_original_utf8_ranges() {
        for (command, query, expected) in [
            ("git status", "gts", vec![0..1, 2..3, 4..5]),
            ("git status", "status", vec![4..10]),
            ("İnfo 设置", "i", vec![0..2]),
            ("İnfo 设置", "设置", vec![6..12]),
        ] {
            assert_eq!(
                super::terminal_autosuggest_highlight_ranges(command, query),
                expected
            );
        }
    }

    #[test]
    fn external_terminal_paths_are_inserted_as_inert_shell_words() {
        let input = external_paths_for_local_terminal(&[
            PathBuf::from("/Applications/Visual Studio Code.app"),
            PathBuf::from("/tmp/it's ready\nnext"),
        ]);

        assert_eq!(
            input.as_deref(),
            Some("'/Applications/Visual Studio Code.app' '/tmp/it'\\''s ready\nnext' ")
        );
    }
}
