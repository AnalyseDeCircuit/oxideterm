// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{
    cell::{Cell, RefCell},
    hash::{DefaultHasher, Hash, Hasher},
    rc::Rc,
};

use gpui::{
    AnyElement, App, Context, Entity, ListAlignment, ListState, MouseButton, MouseDownEvent,
    MouseMoveEvent, Rgba, SharedString, Subscription, Window, div, prelude::*, px, relative, rgb,
    rgba, svg,
};
use oxideterm_gpui_ui::{
    button::{ButtonRadius, ButtonVariant, ToolbarButtonOptions, toolbar_action_button},
    icons::LucideIcon,
    virtual_list::{
        TauriVirtualListSpec, VirtualListSignatureCache,
        sync_tauri_variable_list_state_by_signatures, tauri_virtual_list,
    },
};
use oxideterm_i18n::I18n;
use oxideterm_sftp::{
    SftpTransferItem, SftpTransferState, StoredTransferProgress,
    TransferDirection as SftpTransferDirection, TransferProtocol as RemoteTransferProtocol,
    TransferType as RemoteTransferType, format_file_size, format_transfer_speed,
};
use oxideterm_theme::{AppUiColors, ThemeTokens};

use crate::style::{SftpUiMetrics, sftp_bg, sftp_border, sftp_card_surface, sftp_panel_bg};

const SFTP_TRANSFER_QUEUE_LIST_ESTIMATED_HEIGHT: f32 = 56.0;
const SFTP_TRANSFER_QUEUE_LIST_OVERSCAN: usize = 6;
const SFTP_SIDEBAR_TRANSFER_MAX_ROWS: usize = 3;
const SFTP_INCOMPLETE_TRANSFER_LIST_ESTIMATED_HEIGHT: f32 = 52.0;
const SFTP_INCOMPLETE_TRANSFER_LIST_OVERSCAN: usize = 4;
const SFTP_ICON_SM: f32 = 12.0; // Tauri h-3 w-3
const SFTP_TOOL_BUTTON: f32 = 24.0; // Tauri h-6 w-6
const SFTP_PANEL_80_ALPHA: u32 = 0xcc; // Tauri bg-theme-bg-panel/80
const SFTP_TRANSFER_DEFAULT_BORDER_ALPHA: u32 = 0x00; // Tauri border-transparent until hover
const SFTP_TRANSFER_ERROR_BORDER_ALPHA: u32 = 0x80; // Tauri border-red-500/50
const SFTP_TRANSFER_CANCELLED_BORDER_ALPHA: u32 = 0x4d; // Tauri border-yellow-500/30
const SFTP_TRANSFER_INCOMPLETE_BORDER_ALPHA: u32 = 0x4d; // Tauri border-yellow-500/30
const SFTP_TRANSFER_INCOMPLETE_HOVER_BORDER_ALPHA: u32 = 0x80; // Tauri hover:border-yellow-500/50

fn render_lucide_icon(icon: LucideIcon, size: f32, color: Rgba) -> AnyElement {
    svg()
        .path(icon.path())
        .size(px(size))
        .text_color(color)
        .into_any_element()
}

fn sftp_transfer_queue_row_signature<R>(transfer: &SftpTransferItem<R>) -> u64 {
    let mut hasher = DefaultHasher::new();
    // Progress and speed are read live by visible rows, not part of their layout.
    transfer.id.hash(&mut hasher);
    std::mem::discriminant(&transfer.state).hash(&mut hasher);
    transfer.error.hash(&mut hasher);
    hasher.finish()
}

fn sftp_incomplete_transfer_row_signature(transfer: &StoredTransferProgress) -> u64 {
    let mut hasher = DefaultHasher::new();
    // Recovery rows are keyed by persisted transfer id. Progress, status, and
    // error affect visible row content and can add an error line.
    transfer.transfer_id.hash(&mut hasher);
    transfer.source_path.hash(&mut hasher);
    transfer.total_bytes.hash(&mut hasher);
    transfer.transferred_bytes.hash(&mut hasher);
    std::mem::discriminant(&transfer.status).hash(&mut hasher);
    std::mem::discriminant(&transfer.transfer_type).hash(&mut hasher);
    transfer.error.hash(&mut hasher);
    hasher.finish()
}

fn sftp_incomplete_loading_signature() -> u64 {
    let mut hasher = DefaultHasher::new();
    "sftp-incomplete-loading".hash(&mut hasher);
    hasher.finish()
}

#[derive(Clone)]
struct SftpTransferRowLabels {
    waiting: String,
    paused: String,
    completed: String,
    cancelled: String,
    error: String,
    pause_tooltip: String,
    resume_tooltip: String,
    cancel_tooltip: String,
    remove_tooltip: String,
    discard_tooltip: String,
    reveal_tooltip: String,
    loading: String,
    upload: String,
    download: String,
}

#[derive(Clone)]
struct SftpTransferRowRenderer<R: 'static> {
    ui: SftpUiMetrics,
    source: QueueReader<R>,
    dispatch: QueueDispatch,
    theme: AppUiColors,
    radius: f32,
    mono_font: SharedString,
    labels: SftpTransferRowLabels,
}

#[derive(Clone)]
pub enum SftpQueueRequest {
    SetState {
        id: u64,
        state: SftpTransferState,
    },
    CancelOrRemove {
        id: u64,
    },
    ResumeIncomplete {
        transfer_id: String,
    },
    DiscardIncomplete {
        transfer_id: String,
    },
    RevealLocalPath {
        path: String,
    },
    Tooltip {
        id: String,
        label: String,
        x: f32,
        y: f32,
    },
    ClearTooltip {
        id: String,
    },
    ToggleIncomplete,
    ClearCompleted,
}

impl<R: Clone + 'static> SftpTransferRowRenderer<R> {
    fn sftp_ui_metrics(&self) -> SftpUiMetrics {
        self.ui
    }

    fn status_text(&self, transfer: &SftpTransferItem<R>) -> String {
        match transfer.state {
            SftpTransferState::Pending => self.labels.waiting.clone(),
            SftpTransferState::Active => format_transfer_speed(transfer.speed),
            SftpTransferState::Paused => self.labels.paused.clone(),
            SftpTransferState::Completed => self.labels.completed.clone(),
            SftpTransferState::Cancelled => self.labels.cancelled.clone(),
            SftpTransferState::Error => transfer
                .error
                .clone()
                .unwrap_or_else(|| self.labels.error.clone()),
        }
    }

    fn action_button(
        &self,
        element_id: String,
        icon: LucideIcon,
        label: String,
        action: SftpQueueRequest,
    ) -> AnyElement {
        let ui = self.sftp_ui_metrics();
        let tooltip_id = element_id.clone();
        let tooltip_label = label;
        let tooltip_sftp = self.dispatch.clone();
        let clear_tooltip_id = element_id.clone();
        let clear_sftp = self.dispatch.clone();
        let action_sftp = self.dispatch.clone();

        div()
            .id(element_id)
            .size(px(ui.size(SFTP_TOOL_BUTTON)))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(self.radius))
            .text_color(rgb(self.theme.text))
            .hover({
                let hover = self.theme.bg_hover;
                move |button| button.bg(rgb(hover))
            })
            .cursor_pointer()
            .child(render_lucide_icon(
                icon,
                ui.size(SFTP_ICON_SM),
                rgb(self.theme.text),
            ))
            .on_mouse_move(move |event: &MouseMoveEvent, _window, cx| {
                tooltip_sftp(
                    SftpQueueRequest::Tooltip {
                        id: tooltip_id.clone(),
                        label: tooltip_label.clone(),
                        x: f32::from(event.position.x) + 12.0,
                        y: f32::from(event.position.y) + 16.0,
                    },
                    cx,
                );
            })
            .on_hover(move |hovered: &bool, _window, cx| {
                if !*hovered {
                    clear_sftp(
                        SftpQueueRequest::ClearTooltip {
                            id: clear_tooltip_id.clone(),
                        },
                        cx,
                    );
                }
            })
            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                action_sftp(action.clone(), cx);
                cx.stop_propagation();
            })
            .into_any_element()
    }

    fn render_transfer_actions(&self, transfer: &SftpTransferItem<R>) -> AnyElement {
        let transfer_id = transfer.id;
        let status_color = match transfer.state {
            SftpTransferState::Error => self.theme.error,
            SftpTransferState::Cancelled => self.theme.warning,
            _ => self.theme.text_muted,
        };

        div()
            .flex()
            .items_center()
            .gap(px(4.0))
            .child(match transfer.state {
                SftpTransferState::Completed => {
                    render_lucide_icon(LucideIcon::Check, 16.0, rgb(self.theme.success))
                }
                SftpTransferState::Cancelled | SftpTransferState::Error => {
                    render_lucide_icon(LucideIcon::AlertCircle, 16.0, rgb(status_color))
                }
                _ => div().w(px(0.0)).into_any_element(),
            })
            .when(
                matches!(
                    transfer.state,
                    SftpTransferState::Active | SftpTransferState::Pending
                ),
                |actions| {
                    actions.child(self.action_button(
                        format!("sftp-transfer-pause-{transfer_id}"),
                        LucideIcon::Pause,
                        self.labels.pause_tooltip.clone(),
                        SftpQueueRequest::SetState {
                            id: transfer_id,
                            state: SftpTransferState::Paused,
                        },
                    ))
                },
            )
            .when(transfer.state == SftpTransferState::Paused, |actions| {
                actions.child(self.action_button(
                    format!("sftp-transfer-resume-{transfer_id}"),
                    LucideIcon::Play,
                    self.labels.resume_tooltip.clone(),
                    SftpQueueRequest::SetState {
                        id: transfer_id,
                        state: SftpTransferState::Pending,
                    },
                ))
            })
            .when(
                transfer.state == SftpTransferState::Completed
                    && transfer.direction == SftpTransferDirection::Download,
                |actions| {
                    actions.child(self.action_button(
                        format!("sftp-transfer-reveal-{transfer_id}"),
                        LucideIcon::FolderOpen,
                        self.labels.reveal_tooltip.clone(),
                        SftpQueueRequest::RevealLocalPath {
                            path: transfer.local_path.clone(),
                        },
                    ))
                },
            )
            .child(self.action_button(
                format!("sftp-transfer-dismiss-{transfer_id}"),
                LucideIcon::X,
                if matches!(
                    transfer.state,
                    SftpTransferState::Active
                        | SftpTransferState::Pending
                        | SftpTransferState::Paused
                ) {
                    self.labels.cancel_tooltip.clone()
                } else {
                    self.labels.remove_tooltip.clone()
                },
                SftpQueueRequest::CancelOrRemove { id: transfer_id },
            ))
            .into_any_element()
    }

    fn render_compact_queue_item(&self, transfer: &SftpTransferItem<R>) -> AnyElement {
        let ui = self.sftp_ui_metrics();
        let progress = if transfer.size == 0 {
            0.0
        } else {
            (transfer.transferred as f32 / transfer.size as f32).clamp(0.0, 1.0)
        };
        let indeterminate =
            transfer.size == 0 && matches!(transfer.state, SftpTransferState::Active);
        let status_color = match transfer.state {
            SftpTransferState::Error => self.theme.error,
            SftpTransferState::Cancelled => self.theme.warning,
            _ => self.theme.text_muted,
        };
        let status_text = self.status_text(transfer);

        div()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .px_2()
            .py_1()
            .border_t_1()
            .border_color(rgb(self.theme.border))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .w(px(14.0))
                            .flex_none()
                            .text_center()
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(rgb(self.theme.text_muted))
                            .child(match transfer.direction {
                                SftpTransferDirection::Upload => "↑",
                                SftpTransferDirection::Download => "↓",
                            }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(ui.text_xs))
                            .text_color(rgb(self.theme.text))
                            .child(transfer.name.clone()),
                    )
                    .child(
                        div()
                            .max_w(px(96.0))
                            .truncate()
                            .text_size(px(ui.text_small))
                            .font_family(self.mono_font.clone())
                            .text_color(rgb(status_color))
                            .child(status_text),
                    )
                    .child(self.render_transfer_actions(transfer)),
            )
            .child(
                div()
                    .ml(px(18.0))
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .h(px(4.0))
                            .w_full()
                            .overflow_hidden()
                            .rounded_full()
                            .bg(rgb(self.theme.bg_panel))
                            .child(
                                div()
                                    .h_full()
                                    .w(relative(if indeterminate { 0.35 } else { progress }))
                                    .bg(rgba(
                                        (self.theme.accent << 8)
                                            | if indeterminate { 0x80 } else { 0xff },
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .text_size(px(ui.text_small))
                            .text_color(rgb(self.theme.text_muted))
                            .child(if indeterminate {
                                format_file_size(transfer.transferred)
                            } else {
                                format!(
                                    "{} / {}",
                                    format_file_size(transfer.transferred),
                                    format_file_size(transfer.size)
                                )
                            })
                            .when(!indeterminate, |row| {
                                row.child(format!("{}%", (progress * 100.0).round() as u32))
                            }),
                    ),
            )
            .into_any_element()
    }

    fn render_queue_item(
        &self,
        transfer: &SftpTransferItem<R>,
        index: usize,
        total: usize,
        has_background: bool,
    ) -> AnyElement {
        let ui = self.sftp_ui_metrics();
        let theme = self.theme;
        let progress = if transfer.size == 0 {
            0.0
        } else {
            (transfer.transferred as f32 / transfer.size as f32).clamp(0.0, 1.0)
        };
        let indeterminate =
            transfer.size == 0 && matches!(transfer.state, SftpTransferState::Active);
        let status_color = match transfer.state {
            SftpTransferState::Error => theme.error,
            SftpTransferState::Cancelled => theme.warning,
            _ => theme.text_muted,
        };
        let status_text = self.status_text(transfer);
        let destination_path = match transfer.direction {
            SftpTransferDirection::Upload => &transfer.remote_path,
            SftpTransferDirection::Download => &transfer.local_path,
        };
        let protocol_label = match transfer.protocol {
            RemoteTransferProtocol::Sftp => "SFTP",
            RemoteTransferProtocol::Scp => "SCP",
            RemoteTransferProtocol::Ftp => "FTP",
            RemoteTransferProtocol::Ftps => "FTPS",
            RemoteTransferProtocol::Container => "Container",
        };

        div()
            .px(px(8.0))
            .when(index == 0, |item| item.pt(px(8.0)))
            .pb(px(if index + 1 == total { 8.0 } else { 8.0 }))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(12.0))
                    .p(px(8.0))
                    .rounded(px(self.radius))
                    .border_1()
                    .border_color(match transfer.state {
                        SftpTransferState::Error => {
                            rgba((theme.error << 8) | SFTP_TRANSFER_ERROR_BORDER_ALPHA)
                        }
                        SftpTransferState::Cancelled => {
                            rgba((theme.warning << 8) | SFTP_TRANSFER_CANCELLED_BORDER_ALPHA)
                        }
                        _ => rgba((theme.border << 8) | SFTP_TRANSFER_DEFAULT_BORDER_ALPHA),
                    })
                    .bg(sftp_panel_bg(
                        theme.bg_panel,
                        has_background,
                        SFTP_PANEL_80_ALPHA,
                    ))
                    .hover(move |row| row.border_color(rgb(theme.border)))
                    .text_size(px(ui.text_sm))
                    .child(
                        div()
                            .w(px(16.0))
                            .text_center()
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(rgb(theme.text_muted))
                            .child(match transfer.direction {
                                SftpTransferDirection::Upload => "↑",
                                SftpTransferDirection::Download => "↓",
                            }),
                    )
                    .child(
                        div()
                            .w(px(192.0))
                            .min_w(px(0.0))
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .truncate()
                                    .text_color(rgb(theme.text))
                                    .child(transfer.name.clone()),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(ui.text_small))
                                    .text_color(rgb(theme.text_muted))
                                    .child(format!("{protocol_label} · {destination_path}")),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .h(px(6.0))
                                    .w_full()
                                    .overflow_hidden()
                                    .rounded_full()
                                    .border_1()
                                    .border_color(rgb(theme.border))
                                    .bg(rgb(theme.bg_panel))
                                    .child(
                                        div()
                                            .h_full()
                                            .w(relative(if indeterminate {
                                                0.35
                                            } else {
                                                progress
                                            }))
                                            .bg(rgba(
                                                (theme.accent << 8)
                                                    | if indeterminate { 0x80 } else { 0xff },
                                            )),
                                    ),
                            )
                            // Only visible transfer rows format their progress.
                            .child(
                                div()
                                    .flex()
                                    .justify_between()
                                    .font_features(oxideterm_gpui_ui::tabular_nums_features())
                                    .text_size(px(ui.text_small))
                                    .text_color(rgb(theme.text_muted))
                                    .child(if indeterminate {
                                        format_file_size(transfer.transferred)
                                    } else {
                                        format!(
                                            "{} / {}",
                                            format_file_size(transfer.transferred),
                                            format_file_size(transfer.size)
                                        )
                                    })
                                    .when(!indeterminate, |row| {
                                        row.child(format!("{}%", (progress * 100.0).round() as u32))
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .w(px(96.0))
                            .text_align(gpui::TextAlign::Right)
                            .font_features(oxideterm_gpui_ui::tabular_nums_features())
                            .text_size(px(ui.text_xs))
                            .font_family(self.mono_font.clone())
                            .text_color(rgb(status_color))
                            .child(status_text),
                    )
                    .child(self.render_transfer_actions(transfer)),
            )
            .into_any_element()
    }

    fn render_incomplete_item(
        &self,
        transfer: StoredTransferProgress,
        index: usize,
        has_background: bool,
    ) -> AnyElement {
        let ui = self.sftp_ui_metrics();
        let theme = self.theme;
        let name = transfer
            .source_path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_else(|| transfer.source_path.to_str().unwrap_or(""))
            .to_string();
        let transfer_type = match transfer.transfer_type {
            RemoteTransferType::Upload => self.labels.upload.as_str(),
            RemoteTransferType::Download => self.labels.download.as_str(),
        };
        let protocol = match transfer.protocol {
            RemoteTransferProtocol::Sftp => "SFTP",
            RemoteTransferProtocol::Scp => "SCP",
            RemoteTransferProtocol::Ftp => "FTP",
            RemoteTransferProtocol::Ftps => "FTPS",
            RemoteTransferProtocol::Container => "Container",
        };
        let status = match transfer.status {
            oxideterm_sftp::TransferStatus::Paused => self.labels.paused.clone(),
            oxideterm_sftp::TransferStatus::Failed => self.labels.error.clone(),
            oxideterm_sftp::TransferStatus::Active => format_transfer_speed(0),
            oxideterm_sftp::TransferStatus::Completed => self.labels.completed.clone(),
            oxideterm_sftp::TransferStatus::Cancelled => self.labels.cancelled.clone(),
        };
        let transfer_id = transfer.transfer_id.clone();

        div()
            .px(px(8.0))
            .when(index == 0, |item| item.pt(px(8.0)))
            .pb(px(4.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .p(px(8.0))
                    .rounded(px(self.radius))
                    .border_1()
                    .border_color(rgba(
                        (theme.warning << 8) | SFTP_TRANSFER_INCOMPLETE_BORDER_ALPHA,
                    ))
                    .bg(sftp_panel_bg(
                        theme.bg_panel,
                        has_background,
                        SFTP_PANEL_80_ALPHA,
                    ))
                    .hover(move |row| {
                        row.border_color(rgba(
                            (theme.warning << 8) | SFTP_TRANSFER_INCOMPLETE_HOVER_BORDER_ALPHA,
                        ))
                    })
                    .text_size(px(ui.text_xs))
                    .child(
                        div()
                            .w(px(16.0))
                            .text_center()
                            .text_color(rgb(theme.warning))
                            .font_weight(gpui::FontWeight::BOLD)
                            .child(match transfer.transfer_type {
                                RemoteTransferType::Upload => "↑",
                                RemoteTransferType::Download => "↓",
                            }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .child(div().truncate().text_color(rgb(theme.text)).child(name))
                            .child(
                                div()
                                    .flex()
                                    .gap(px(8.0))
                                    .font_features(oxideterm_gpui_ui::tabular_nums_features())
                                    .text_size(px(ui.text_small))
                                    .text_color(rgb(theme.text_muted))
                                    .child(format!("{transfer_type} · {protocol}"))
                                    .child("•")
                                    .child(format!("{:.0}%", transfer.progress_percent()))
                                    .child("•")
                                    .child(format!(
                                        "{} / {}",
                                        format_file_size(transfer.transferred_bytes),
                                        format_file_size(transfer.total_bytes)
                                    )),
                            )
                            .when_some(transfer.error.clone(), |row, error| {
                                row.child(
                                    div()
                                        .text_size(px(ui.text_small))
                                        .text_color(rgb(theme.error))
                                        .truncate()
                                        .child(error),
                                )
                            }),
                    )
                    .child(
                        div()
                            .text_size(px(ui.text_small))
                            .text_color(rgb(theme.text_muted))
                            .child(status),
                    )
                    .when(transfer.is_incomplete(), |row| {
                        row.child(self.action_button(
                            format!("sftp-incomplete-resume-{transfer_id}"),
                            LucideIcon::RotateCcw,
                            self.labels.resume_tooltip.clone(),
                            SftpQueueRequest::ResumeIncomplete {
                                transfer_id: transfer_id.clone(),
                            },
                        ))
                        .when(transfer.remote_relay.is_some(), |row| {
                            row.child(self.action_button(
                                format!("sftp-incomplete-discard-{transfer_id}"),
                                LucideIcon::Trash2,
                                self.labels.discard_tooltip.clone(),
                                SftpQueueRequest::DiscardIncomplete {
                                    transfer_id: transfer_id.clone(),
                                },
                            ))
                        })
                    }),
            )
            .into_any_element()
    }

    fn render_loading_item(&self) -> AnyElement {
        let ui = self.sftp_ui_metrics();
        div()
            .px(px(8.0))
            .py(px(8.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(8.0))
                    .text_size(px(ui.text_xs))
                    .text_color(rgb(self.theme.text_muted))
                    .child(render_lucide_icon(
                        LucideIcon::RefreshCw,
                        ui.size(SFTP_ICON_SM),
                        rgb(self.theme.text_muted),
                    ))
                    .child(self.labels.loading.clone()),
            )
            .into_any_element()
    }
}

type QueueReader<R> = Rc<dyn for<'a> Fn(&'a App) -> Option<SftpQueueData<'a, R>>>;
type QueueDispatch = Rc<dyn Fn(SftpQueueRequest, &mut App)>;

fn sidebar_transfers<'a, R: Eq>(
    items: &'a [SftpTransferItem<R>],
    remote: &R,
) -> (usize, usize, Vec<&'a SftpTransferItem<R>>) {
    let priority = |item: &SftpTransferItem<R>| match item.state {
        SftpTransferState::Active => 0,
        SftpTransferState::Pending => 1,
        SftpTransferState::Paused => 2,
        SftpTransferState::Error => 3,
        SftpTransferState::Completed => 4,
        SftpTransferState::Cancelled => 5,
    };
    let mut total = 0;
    let mut active = 0;
    let mut rows: Vec<&SftpTransferItem<R>> = Vec::new();
    for item in items.iter().rev().filter(|item| &item.remote_id == remote) {
        total += 1;
        let rank = priority(item);
        active += usize::from(rank <= 1);
        // Insert after ties: newer transfers already occupy the earlier slots.
        let index = rows.partition_point(|row| priority(row) <= rank);
        if index < SFTP_SIDEBAR_TRANSFER_MAX_ROWS {
            if rows.len() == SFTP_SIDEBAR_TRANSFER_MAX_ROWS {
                rows.pop();
            }
            rows.insert(index, item);
        }
    }
    (total, active, rows)
}

#[test]
fn sidebar_prefers_active_then_newest_within_one_remote() {
    use SftpTransferState::{Active, Completed, Pending};
    let items = [
        (1, Active),
        (1, Pending),
        (1, Active),
        (1, Pending),
        (1, Completed),
        (2, Active),
    ]
    .into_iter()
    .enumerate()
    .map(|(id, (remote_id, state))| SftpTransferItem {
        id: id as u64,
        remote_id,
        state,
        transfer_id: id.to_string(),
        batch_id: None,
        name: String::new(),
        local_path: String::new(),
        remote_path: String::new(),
        direction: SftpTransferDirection::Upload,
        protocol: RemoteTransferProtocol::Sftp,
        size: 1,
        transferred: 0,
        speed: 0,
        error: None,
    })
    .collect::<Vec<_>>();
    let (total, active, visible) = sidebar_transfers(&items, &1);
    assert_eq!((total, active), (5, 4));
    assert_eq!(
        visible.iter().map(|row| row.id).collect::<Vec<_>>(),
        [2, 0, 3]
    );
}

pub struct SftpQueueData<'a, R> {
    pub transfers: &'a [SftpTransferItem<R>],
    pub revision: u64,
    pub incomplete_revision: u64,
    pub incomplete_transfers: &'a [StoredTransferProgress],
    pub incomplete_load_inflight: bool,
    pub show_incomplete: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum QueueKey {
    Transfers {
        revision: u64,
        len: usize,
        last_id: Option<u64>,
    },
    Recovery {
        revision: u64,
        len: usize,
        loading: bool,
    },
}

impl<R> SftpQueueData<'_, R> {
    fn key(&self) -> QueueKey {
        QueueKey::Transfers {
            revision: self.revision,
            len: self.transfers.len(),
            last_id: self.transfers.last().map(|row| row.id),
        }
    }
}

struct SidebarRows<R> {
    key: QueueKey,
    remote: R,
    total: usize,
    active: usize,
    indices: Vec<usize>,
}

#[derive(Clone)]
pub enum QueueTextKey {
    Count(usize),
    Label(&'static str),
}

pub enum QueuePresentation<R> {
    Sidebar(R),
    Expanded { height: f32, has_background: bool },
}

pub struct SftpQueueFrame<R> {
    pub presentation: QueuePresentation<R>,
    pub tokens: ThemeTokens,
    pub i18n: I18n,
    pub mono_font: SharedString,
    pub selectable_text: Rc<dyn Fn(&str, QueueTextKey, String, u32) -> AnyElement>,
}

struct QueueList {
    state: ListState,
    cache: RefCell<VirtualListSignatureCache>,
    measured: Cell<Option<(QueueKey, u32)>>,
}

impl QueueList {
    fn new(estimated_height: f32, overscan: usize) -> Self {
        Self {
            state: ListState::new(
                0,
                ListAlignment::Top,
                TauriVirtualListSpec::new(px(estimated_height), overscan).overdraw(),
            )
            .measure_all(),
            cache: RefCell::default(),
            measured: Cell::default(),
        }
    }
}

pub struct SftpQueueView<R: 'static> {
    source: QueueReader<R>,
    dispatch: QueueDispatch,
    frame: SftpQueueFrame<R>,
    active_list: QueueList,
    counts: Cell<Option<(QueueKey, usize, bool)>>,
    sidebar: RefCell<Option<SidebarRows<R>>>,
    incomplete_list: QueueList,
    _observation: Subscription,
}

impl<R: Clone + Hash + Eq + 'static> SftpQueueView<R> {
    pub fn new<T: 'static>(
        frame: SftpQueueFrame<R>,
        source: &Entity<T>,
        read: for<'a> fn(&'a T) -> SftpQueueData<'a, R>,
        dispatch: QueueDispatch,
        cx: &mut Context<Self>,
    ) -> Self {
        let observation = cx.observe(source, |_, _, cx| cx.notify());
        let weak_source = source.downgrade();
        Self {
            source: Rc::new(move |cx| weak_source.upgrade().map(|source| read(source.read(cx)))),
            dispatch,
            frame,
            counts: Cell::default(),
            sidebar: RefCell::default(),
            active_list: QueueList::new(
                SFTP_TRANSFER_QUEUE_LIST_ESTIMATED_HEIGHT,
                SFTP_TRANSFER_QUEUE_LIST_OVERSCAN,
            ),
            incomplete_list: QueueList::new(
                SFTP_INCOMPLETE_TRANSFER_LIST_ESTIMATED_HEIGHT,
                SFTP_INCOMPLETE_TRANSFER_LIST_OVERSCAN,
            ),
            _observation: observation,
        }
    }

    pub fn configure(&mut self, frame: SftpQueueFrame<R>, cx: &mut Context<Self>) {
        self.frame = frame;
        cx.notify();
    }

    fn sftp_ui_metrics(&self) -> SftpUiMetrics {
        SftpUiMetrics::from_tokens(&self.frame.tokens)
    }

    fn render_selectable_display_text(
        &self,
        scope: &str,
        key: QueueTextKey,
        text: String,
        color: u32,
    ) -> AnyElement {
        (self.frame.selectable_text)(scope, key, text, color)
    }

    fn queue_listener(
        &self,
        request: SftpQueueRequest,
    ) -> impl Fn(&MouseDownEvent, &mut Window, &mut App) + use<R> {
        let dispatch = self.dispatch.clone();
        move |_, _, cx| {
            dispatch(request.clone(), cx);
            cx.stop_propagation();
        }
    }

    fn sftp_transfer_row_renderer(&self) -> SftpTransferRowRenderer<R> {
        SftpTransferRowRenderer {
            ui: self.sftp_ui_metrics(),
            source: self.source.clone(),
            dispatch: self.dispatch.clone(),
            theme: self.frame.tokens.ui,
            radius: self.frame.tokens.radii.sm,
            mono_font: self.frame.mono_font.clone(),
            labels: SftpTransferRowLabels {
                waiting: self.frame.i18n.t("sftp.queue.status_waiting"),
                paused: self.frame.i18n.t("sftp.queue.status_paused"),
                completed: self.frame.i18n.t("sftp.queue.status_completed"),
                cancelled: self.frame.i18n.t("sftp.queue.status_cancelled"),
                error: self.frame.i18n.t("sftp.queue.status_error"),
                pause_tooltip: self.frame.i18n.t("sftp.queue.pause_tooltip"),
                resume_tooltip: self.frame.i18n.t("sftp.queue.resume_tooltip"),
                cancel_tooltip: self.frame.i18n.t("sftp.queue.cancel_tooltip"),
                remove_tooltip: self.frame.i18n.t("sftp.queue.remove_tooltip"),
                discard_tooltip: self.frame.i18n.t("sftp.queue.discard_tooltip"),
                reveal_tooltip: self.frame.i18n.t("fileManager.revealInFileManager"),
                loading: self.frame.i18n.t("sftp.queue.loading"),
                upload: self.frame.i18n.t("fileManager.upload"),
                download: self.frame.i18n.t("fileManager.download"),
            },
        }
    }

    fn render_sftp_sidebar_transfer_queue(&self, remote_id: &R, cx: &App) -> Option<AnyElement> {
        let ui = self.sftp_ui_metrics();
        let sftp = (self.source)(cx)?;
        let key = sftp.key();
        let mut sidebar = self.sidebar.borrow_mut();
        if sidebar
            .as_ref()
            .is_none_or(|rows| rows.key != key || &rows.remote != remote_id)
        {
            let (total, active, rows) = sidebar_transfers(sftp.transfers, remote_id);
            let indices = rows
                .into_iter()
                .filter_map(|item| {
                    sftp.transfers
                        .binary_search_by_key(&item.id, |row| row.id)
                        .ok()
                })
                .collect();
            *sidebar = Some(SidebarRows {
                key,
                remote: remote_id.clone(),
                total,
                active,
                indices,
            });
        }
        let rows = sidebar.as_ref().unwrap();
        let (transfer_count, active_count) = (rows.total, rows.active);
        let transfers = rows.indices.iter().map(|&index| &sftp.transfers[index]);
        if transfer_count == 0 {
            return None;
        }

        let theme = self.frame.tokens.ui;
        let renderer = self.sftp_transfer_row_renderer();
        Some(
            div()
                .flex_none()
                .w_full()
                .flex()
                .flex_col()
                .border_t_1()
                .border_color(rgb(theme.border))
                .bg(rgb(theme.bg))
                .child(
                    div()
                        .h(px(ui.size(29.0)))
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_2()
                        .text_size(px(ui.text_xs))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(rgb(theme.text_muted))
                        .child(self.queue_title(active_count))
                        .child(
                            div()
                                .rounded_full()
                                .bg(rgb(theme.bg_panel))
                                .px_2()
                                .text_size(px(ui.text_small))
                                .font_weight(gpui::FontWeight::NORMAL)
                                .child(transfer_count.to_string()),
                        ),
                )
                // This is a projection of the shared transfer entity. Hiding the
                // sidebar never cancels or takes ownership of a transfer task.
                .children(
                    transfers
                        .into_iter()
                        .map(|transfer| renderer.render_compact_queue_item(transfer)),
                )
                .into_any_element(),
        )
    }

    fn render_sftp_transfer_queue(
        &self,
        queue_height: f32,
        has_background: bool,
        cx: &App,
    ) -> AnyElement {
        let ui = self.sftp_ui_metrics();
        let theme = self.frame.tokens.ui;
        let (active_count, has_completed, incomplete_count, show_incomplete, transfers_empty) = {
            let Some(sftp) = (self.source)(cx) else {
                return div().into_any_element();
            };
            let key = sftp.key();
            let (active, completed) = match self.counts.get() {
                Some((previous, active, completed)) if previous == key => (active, completed),
                _ => {
                    let mut active = 0;
                    let mut completed = false;
                    for item in sftp.transfers {
                        match item.state {
                            SftpTransferState::Active | SftpTransferState::Pending => active += 1,
                            SftpTransferState::Completed => completed = true,
                            _ => {}
                        }
                    }
                    self.counts.set(Some((key, active, completed)));
                    (active, completed)
                }
            };
            (
                active,
                completed,
                sftp.incomplete_transfers.len(),
                sftp.show_incomplete,
                sftp.transfers.is_empty(),
            )
        };
        let has_incomplete = incomplete_count > 0;

        let modern = self.frame.tokens.is_modern_shell();
        div()
            .h(px(queue_height))
            .flex_none()
            .flex()
            .flex_col()
            .bg(if modern && !has_background && theme.is_light() {
                rgb(theme.bg_card)
            } else {
                sftp_bg(theme.bg, has_background)
            })
            .when(modern, |el| {
                el.rounded(px(self.frame.tokens.radii.lg))
                    .overflow_hidden()
                    .clip_rounded()
                    .border_1()
                    .border_color(oxideterm_gpui_ui::control_border_color(&self.frame.tokens))
            })
            .when(!modern, |el| {
                el.border_t_1()
                    .border_color(sftp_border(theme.border, has_background))
            })
            .child(
                div()
                    .h(px(ui.size(29.0)))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .px(px(if modern { 10.0 } else { 8.0 }))
                    .py(px(4.0))
                    .bg(if modern {
                        if has_background {
                            rgba((theme.bg_panel << 8) | 0x66)
                        } else if theme.is_light() {
                            rgb(theme.bg_secondary)
                        } else {
                            rgb(theme.bg_panel)
                        }
                    } else {
                        sftp_panel_bg(theme.bg_panel, has_background, 0xff)
                    })
                    .border_b_1()
                    .border_color(if modern {
                        oxideterm_gpui_ui::hairline_divider_color(
                            &self.frame.tokens,
                            has_background,
                        )
                    } else {
                        sftp_border(theme.border, has_background)
                    })
                    .child(
                        div()
                            .flex()
                            .flex_1()
                            .min_w(px(0.0))
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .text_size(px(ui.text_xs))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(theme.text_muted))
                            .child(self.render_selectable_display_text(
                                "sftp-queue-title",
                                QueueTextKey::Count(active_count),
                                self.queue_title(active_count),
                                theme.text_muted,
                            ))
                            .child(
                                div()
                                    .min_w(px(0.0))
                                    .truncate()
                                    .font_weight(gpui::FontWeight::NORMAL)
                                    .text_color(rgb(theme.text_muted))
                                    .child(self.frame.i18n.t("sftp.queue.shortcut_hint")),
                            )
                            .when(has_incomplete, |row| {
                                row.child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(4.0))
                                        .text_color(rgb(theme.accent))
                                        .child(render_lucide_icon(
                                            LucideIcon::History,
                                            ui.size(SFTP_ICON_SM),
                                            rgb(theme.accent),
                                        ))
                                        .child(self.frame.i18n.t_count(
                                            "sftp.queue.incomplete_count",
                                            incomplete_count as u64,
                                        ))
                                        .cursor_pointer()
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            self.queue_listener(SftpQueueRequest::ToggleIncomplete),
                                        ),
                                )
                            }),
                    )
                    .when(has_completed, |header| {
                        header.child(toolbar_action_button(
                            &self.frame.tokens,
                            self.frame.i18n.t("sftp.queue.clear_done"),
                            None,
                            ToolbarButtonOptions {
                                text_color: Some(rgb(theme.text)),
                                hover_background: Some(rgb(theme.bg_hover)),
                                // Queue toolbar labels are controls, so they stay out of
                                // read-only selection ownership and share button action guards.
                                ..ToolbarButtonOptions::compact_text(
                                    ButtonVariant::Ghost,
                                    ButtonRadius::Sm,
                                    ui.size(24.0),
                                    8.0,
                                    ui.text_xs,
                                )
                            },
                            self.queue_listener(SftpQueueRequest::ClearCompleted),
                        ))
                    }),
            )
            .when(show_incomplete && has_incomplete, |queue| {
                queue.child(self.render_sftp_incomplete_section(has_background, cx))
            })
            .child(
                div()
                    .id("sftp-transfer-queue-scroll")
                    .flex_1()
                    .min_h(px(0.0))
                    .when(transfers_empty, |body| {
                        body.child(
                            div()
                                .size_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(px(ui.text_sm))
                                .text_color(rgb(theme.text_muted))
                                .child(self.render_selectable_display_text(
                                    "sftp-queue-empty",
                                    QueueTextKey::Label("empty"),
                                    self.frame.i18n.t("sftp.queue.empty"),
                                    theme.text_muted,
                                )),
                        )
                    })
                    .when(!transfers_empty, |body| {
                        self.sync_sftp_transfer_queue_list_state(cx);
                        let state = self.active_list.state.clone();
                        let spec = self.sftp_transfer_queue_list_spec();
                        let renderer = self.sftp_transfer_row_renderer();
                        body.child(tauri_virtual_list(
                            state,
                            spec,
                            move |index, _window, cx| {
                                let Some(sftp) = (renderer.source)(cx) else {
                                    return div().into_any_element();
                                };
                                let total = sftp.transfers.len();
                                let transfer = sftp.transfers.get(index);
                                transfer
                                    .map(|transfer| {
                                        renderer.render_queue_item(
                                            transfer,
                                            index,
                                            total,
                                            has_background,
                                        )
                                    })
                                    .unwrap_or_else(|| div().into_any_element())
                            },
                        ))
                    }),
            )
            .into_any_element()
    }

    fn sync_sftp_transfer_queue_list_state(&self, cx: &App) {
        // Font changes must invalidate cached row measurements even when progress is unchanged.
        let Some(sftp) = (self.source)(cx) else {
            return;
        };
        let measured = (sftp.key(), self.frame.tokens.metrics.ui_text_xs.to_bits());
        if self.active_list.measured.get() == Some(measured) {
            return;
        }
        self.active_list.measured.set(Some(measured));
        let signatures = sftp
            .transfers
            .iter()
            .map(|transfer| {
                sftp_transfer_queue_row_signature(transfer)
                    ^ u64::from(self.frame.tokens.metrics.ui_text_xs.to_bits())
            })
            .collect::<Vec<_>>();
        sync_tauri_variable_list_state_by_signatures(
            &self.active_list.state,
            &mut self.active_list.cache.borrow_mut(),
            "sftp-transfer-queue",
            &signatures,
            self.sftp_transfer_queue_list_spec(),
        );
    }

    fn sftp_transfer_queue_list_spec(&self) -> TauriVirtualListSpec {
        let ui = self.sftp_ui_metrics();
        TauriVirtualListSpec::new(
            px(ui.size(SFTP_TRANSFER_QUEUE_LIST_ESTIMATED_HEIGHT)),
            SFTP_TRANSFER_QUEUE_LIST_OVERSCAN,
        )
    }

    fn render_sftp_incomplete_section(&self, has_background: bool, cx: &App) -> AnyElement {
        let ui = self.sftp_ui_metrics();
        let theme = self.frame.tokens.ui;
        sftp_card_surface(
            div()
                .border_b_1()
                .border_color(sftp_border(theme.border, has_background))
                .bg(sftp_panel_bg(theme.bg_card, has_background, 0xff)),
            theme.bg_card,
        )
        .child(
            div()
                .px(px(8.0))
                .py(px(4.0))
                .text_size(px(ui.text_small))
                .text_color(rgb(theme.text_muted))
                .child(
                    self.render_selectable_display_text(
                        "sftp-incomplete-title",
                        QueueTextKey::Label("title"),
                        self.frame
                            .i18n
                            .t("sftp.queue.incomplete_title")
                            .to_uppercase(),
                        theme.text_muted,
                    ),
                ),
        )
        .child(
            div()
                .id("sftp-incomplete-transfer-scroll")
                .h(px(self.sftp_incomplete_transfer_list_height(cx)))
                .when(
                    self.sftp_incomplete_transfer_list_item_count(cx) > 0,
                    |list| {
                        self.sync_sftp_incomplete_transfer_list_state(cx);
                        let state = self.incomplete_list.state.clone();
                        let spec = self.sftp_incomplete_transfer_list_spec();
                        let renderer = self.sftp_transfer_row_renderer();
                        list.child(tauri_virtual_list(
                            state,
                            spec,
                            move |index, _window, cx| {
                                (renderer.source)(cx)
                                    .and_then(|sftp| sftp.incomplete_transfers.get(index))
                                    .cloned()
                                    .map(|transfer| {
                                        renderer.render_incomplete_item(
                                            transfer,
                                            index,
                                            has_background,
                                        )
                                    })
                                    .unwrap_or_else(|| renderer.render_loading_item())
                            },
                        ))
                    },
                ),
        )
        .into_any_element()
    }

    fn sftp_incomplete_transfer_list_item_count(&self, cx: &App) -> usize {
        (self.source)(cx).map_or(0, |sftp| {
            sftp.incomplete_transfers.len() + usize::from(sftp.incomplete_load_inflight)
        })
    }

    fn sftp_incomplete_transfer_list_height(&self, cx: &App) -> f32 {
        let ui = self.sftp_ui_metrics();
        (self.sftp_incomplete_transfer_list_item_count(cx) as f32
            * ui.size(SFTP_INCOMPLETE_TRANSFER_LIST_ESTIMATED_HEIGHT))
        .min(128.0)
    }

    fn sync_sftp_incomplete_transfer_list_state(&self, cx: &App) {
        let Some(sftp) = (self.source)(cx) else {
            return;
        };
        let key = QueueKey::Recovery {
            revision: sftp.incomplete_revision,
            len: sftp.incomplete_transfers.len(),
            loading: sftp.incomplete_load_inflight,
        };
        let measured = (key, self.frame.tokens.metrics.ui_text_xs.to_bits());
        if self.incomplete_list.measured.get() == Some(measured) {
            return;
        }
        self.incomplete_list.measured.set(Some(measured));
        let mut signatures = sftp
            .incomplete_transfers
            .iter()
            .map(|transfer| {
                sftp_incomplete_transfer_row_signature(transfer)
                    ^ u64::from(self.frame.tokens.metrics.ui_text_xs.to_bits())
            })
            .collect::<Vec<_>>();
        if sftp.incomplete_load_inflight {
            signatures.push(
                sftp_incomplete_loading_signature()
                    ^ u64::from(self.frame.tokens.metrics.ui_text_xs.to_bits()),
            );
        }
        sync_tauri_variable_list_state_by_signatures(
            &self.incomplete_list.state,
            &mut self.incomplete_list.cache.borrow_mut(),
            "sftp-incomplete-transfers",
            &signatures,
            self.sftp_incomplete_transfer_list_spec(),
        );
    }

    fn sftp_incomplete_transfer_list_spec(&self) -> TauriVirtualListSpec {
        let ui = self.sftp_ui_metrics();
        TauriVirtualListSpec::new(
            px(ui.size(SFTP_INCOMPLETE_TRANSFER_LIST_ESTIMATED_HEIGHT)),
            SFTP_INCOMPLETE_TRANSFER_LIST_OVERSCAN,
        )
    }

    fn queue_title(&self, active_count: usize) -> String {
        let mut title = self.frame.i18n.t("sftp.queue.title").to_uppercase();
        if active_count > 0 {
            title.push(' ');
            title.push_str(
                &self
                    .frame
                    .i18n
                    .t_count("sftp.queue.active_count", active_count as u64),
            );
        }
        title
    }
}

impl<R: Clone + Hash + Eq + 'static> Render for SftpQueueView<R> {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        match &self.frame.presentation {
            QueuePresentation::Sidebar(remote) => self
                .render_sftp_sidebar_transfer_queue(remote, cx)
                .unwrap_or_else(|| div().into_any_element()),
            QueuePresentation::Expanded {
                height,
                has_background,
            } => self.render_sftp_transfer_queue(*height, *has_background, cx),
        }
    }
}
