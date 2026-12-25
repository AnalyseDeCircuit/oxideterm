//! Owns the packages Host Tool UI and request lifecycle.

use super::*;

mod snapshot;

impl HostToolsEntity {
    #[allow(clippy::too_many_arguments)]
    pub fn render_host_packages_panel(
        &self,
        search_ime: HostToolsPlainTextImeFrame,
        sidebar_width: f32,
        tokens: &ThemeTokens,
        i18n: &I18n,
        mono_font_family: SharedString,
        selectable_text: &HostToolsText,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let connections = self.monitor_connections();
        if connections.is_empty() {
            return host_tools_center_state(
                "lucide/archive.svg",
                tokens.ui.text_muted,
                i18n.t("profiler.panel.no_connection"),
                selectable_text,
                cx,
            );
        }

        let Some(selected_connection_id) = self.selected_connection_id_owned() else {
            return div().into_any_element();
        };
        let selected_id = selected_connection_id.as_str();
        let snapshot = self.package_snapshot_for(selected_id);
        let rows = snapshot
            .as_ref()
            .map(|snapshot| {
                visible_package_rows(
                    &snapshot.entries,
                    &self.ui.host_package_search_query,
                    self.package_filter(),
                )
            })
            .unwrap_or_default();
        let status = snapshot
            .as_ref()
            .map(|snapshot| snapshot.status.clone())
            .unwrap_or_default();
        self.sync_host_package_list_state(&rows, selected_id);
        let snapshot_in_flight = self.package_snapshot_in_flight();

        div()
            .id("host-packages-panel")
            .w_full()
            .min_w_0()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(
                div()
                    .flex_none()
                    .w_full()
                    .min_w_0()
                    .px_3()
                    .pt_3()
                    .pb_2()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .border_b_1()
                    .border_color(rgba((tokens.ui.border << 8) | MONITOR_BORDER_ALPHA))
                    .child(self.render_host_package_search(&search_ime, tokens, i18n, cx))
                    .child(self.render_host_package_filter_row(snapshot, tokens, i18n, cx))
                    .child(self.render_host_package_status_row(
                        rows.len(),
                        status.clone(),
                        tokens,
                        i18n,
                    )),
            )
            .child(self.render_host_package_list(
                rows,
                snapshot_in_flight,
                status,
                selected_id,
                sidebar_width,
                tokens,
                i18n,
                mono_font_family,
                selectable_text,
                cx,
            ))
            .into_any_element()
    }

    fn render_host_package_search(
        &self,
        ime: &HostToolsPlainTextImeFrame,
        tokens: &ThemeTokens,
        i18n: &I18n,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let input = ime.input();
        let anchor_frame = ime.clone();
        text_input_anchor_probe(
            ime.anchor_id(),
            ime.text_input(
                tokens,
                TextInputView {
                    value: &self.ui.host_package_search_query,
                    placeholder: i18n.t("sidebar.host_packages.search_placeholder"),
                    focused: self.ui.input_is_focused(input),
                    caret_visible: ime.caret_visible(),
                    secret: false,
                    selected_all: false,
                    selected_range: ime.selected_range(),
                    marked_text: ime.marked_text(),
                },
            )
            .h(px(34.0))
            .cursor(CursorStyle::IBeam)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |host_tools, event: &MouseDownEvent, window, cx| {
                    host_tools.ui.focus_input(input);
                    // Shared window IME selection crosses as a data-only one-shot intent.
                    window.dispatch_action(
                        Box::new(HostToolsWindowRequest::new(
                            HostToolsWindowIntent::BeginPlainTextImeSelection {
                                input,
                                event: event.clone(),
                            },
                        )),
                        cx,
                    );
                    cx.stop_propagation();
                }),
            ),
            move |anchor, _window, _cx| {
                anchor_frame.update_anchor(anchor);
            },
        )
        .into_any_element()
    }

    fn render_host_package_filter_row(
        &self,
        snapshot: Option<&ResourcePackageSnapshot>,
        tokens: &ThemeTokens,
        i18n: &I18n,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut row = div()
            .id("host-package-filter-scroll")
            .flex()
            .flex_wrap()
            .items_center()
            .gap_1()
            .min_w_0();
        // Manager chips follow what the selected host reports, so the rail
        // shows winget on Windows and apt/dnf/pacman/brew elsewhere.
        let managers = snapshot
            .map(|snapshot| snapshot.managers.as_slice())
            .unwrap_or(&[]);
        for filter in package_filter_options(managers) {
            row = row.child(self.render_host_package_filter_chip(filter, tokens, i18n, cx));
        }
        row.into_any_element()
    }

    fn render_host_package_filter_chip(
        &self,
        filter: PackageFilter,
        tokens: &ThemeTokens,
        i18n: &I18n,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let active = self.package_filter() == filter;
        let theme = tokens.ui;
        div()
            .flex_none()
            .h(px(tokens.metrics.ui_button_sm_height * 0.75))
            .px(px(tokens.spacing.two))
            .flex()
            .items_center()
            .rounded(px(tokens.radii.md))
            .cursor_pointer()
            .bg(if active {
                rgb(theme.bg_hover)
            } else {
                rgba(0x00000000)
            })
            .text_size(px(tokens.metrics.ui_text_xs))
            .text_color(if active {
                rgb(theme.text)
            } else {
                rgb(theme.text_muted)
            })
            .hover(move |chip| chip.bg(rgb(theme.bg_hover)))
            .child(i18n.t(package_filter_label_key(filter)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |host_tools, _event, _window, cx| {
                    // Filtering changes only the local package projection.
                    host_tools.select_package_filter(filter, cx);
                    cx.stop_propagation();
                }),
            )
            .into_any_element()
    }

    fn render_host_package_status_row(
        &self,
        visible_count: usize,
        status: ResourcePackageStatus,
        tokens: &ThemeTokens,
        i18n: &I18n,
    ) -> AnyElement {
        let theme = tokens.ui;
        let capability_label = match status {
            ResourcePackageStatus::Available {
                capability: PackageCommandCapability::Full,
                ..
            } => i18n.t("sidebar.host_packages.capability.full"),
            ResourcePackageStatus::Available {
                capability: PackageCommandCapability::Partial,
                ..
            } => i18n.t("sidebar.host_packages.capability.partial"),
            _ => i18n.t("sidebar.host_packages.capability.unknown"),
        };
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .min_w_0()
            .text_size(px(tokens.metrics.ui_text_2xs))
            .text_color(rgb(theme.text_muted))
            .child(div().min_w_0().flex_1().truncate().child(format!(
                "{} {} · {}",
                visible_count,
                i18n.t("sidebar.host_packages.count_suffix"),
                capability_label
            )))
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_host_package_list(
        &self,
        rows: Vec<ResourcePackageEntry>,
        loading: bool,
        status: ResourcePackageStatus,
        selected_id: &str,
        sidebar_width: f32,
        tokens: &ThemeTokens,
        i18n: &I18n,
        mono_font_family: SharedString,
        selectable_text: &HostToolsText,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let partial_error = match &status {
            ResourcePackageStatus::Error { message } if !rows.is_empty() => {
                Some(self.render_inline_failure(
                    selected_id,
                    message.clone(),
                    tokens,
                    i18n,
                    selectable_text,
                    cx,
                ))
            }
            _ => None,
        };
        if loading && rows.is_empty() {
            return host_tools_center_state(
                "lucide/archive.svg",
                tokens.ui.text_muted,
                i18n.t("sidebar.host_packages.loading"),
                selectable_text,
                cx,
            );
        }
        match status {
            ResourcePackageStatus::Unavailable => {
                return host_tools_center_state(
                    "lucide/archive.svg",
                    tokens.ui.text_muted,
                    i18n.t("sidebar.host_packages.unavailable"),
                    selectable_text,
                    cx,
                );
            }
            ResourcePackageStatus::Error { message } if rows.is_empty() => {
                return self.render_inventory_failure(
                    selected_id,
                    message,
                    tokens,
                    i18n,
                    selectable_text,
                    cx,
                );
            }
            ResourcePackageStatus::Unknown
            | ResourcePackageStatus::Available { .. }
            | ResourcePackageStatus::Error { .. } => {}
        }
        if rows.is_empty() {
            return host_tools_center_state(
                "lucide/archive.svg",
                tokens.ui.text_muted,
                i18n.t("sidebar.host_packages.empty"),
                selectable_text,
                cx,
            );
        }

        let rows = Arc::new(rows);
        let selected_id = Arc::new(selected_id.to_string());
        let state = self.package_list_state();
        let spec = TauriVirtualListSpec::new(px(HOST_PACKAGE_LIST_ESTIMATED_ROW_HEIGHT), 8);
        let host_tools = cx.entity();
        let show_context_columns = sidebar_width >= HOST_PACKAGE_CONTEXT_COLUMNS_MIN_WIDTH;
        let row_tokens = *tokens;
        let row_i18n = i18n.clone();
        let row_mono_font_family = mono_font_family;
        div()
            .w_full()
            .min_w_0()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .overflow_hidden()
            .when_some(partial_error, |panel, error| panel.child(error))
            .child(Self::render_host_package_table_header(
                show_context_columns,
                tokens,
                i18n,
            ))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .child(tauri_virtual_list(
                        state,
                        spec,
                        move |index, _window, cx| {
                            host_tools.update(cx, |host_tools, cx| {
                                host_tools.render_host_package_row(
                                    selected_id.as_str(),
                                    index,
                                    rows.get(index).cloned(),
                                    show_context_columns,
                                    &row_tokens,
                                    &row_i18n,
                                    row_mono_font_family.clone(),
                                    cx,
                                )
                            })
                        },
                    )),
            )
            .into_any_element()
    }

    fn render_host_package_table_header(
        show_context_columns: bool,
        tokens: &ThemeTokens,
        i18n: &I18n,
    ) -> AnyElement {
        let theme = tokens.ui;
        div()
            .flex_none()
            .w_full()
            .min_w_0()
            .h(px(host_scaled_px(tokens, HOST_PACKAGE_TABLE_HEADER_HEIGHT)))
            .px_3()
            .flex()
            .items_center()
            .gap_2()
            .border_b_1()
            .border_color(rgba((theme.border << 8) | MONITOR_BORDER_ALPHA))
            .bg(rgb(theme.bg))
            .text_size(px(tokens.metrics.ui_text_2xs))
            .text_color(rgb(theme.text_muted))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .child(i18n.t("sidebar.host_packages.columns.package")),
            )
            .child(
                div()
                    .flex_none()
                    .when(show_context_columns, |col| {
                        col.w(px(HOST_PACKAGE_STATUS_COLUMN_WIDTH))
                    })
                    .when(!show_context_columns, |col| col.flex().justify_end())
                    .truncate()
                    .child(i18n.t("sidebar.host_packages.columns.status")),
            )
            .when(show_context_columns, |header| {
                header
                    .child(
                        div()
                            .flex_none()
                            .w(px(HOST_PACKAGE_VERSION_COLUMN_WIDTH))
                            .truncate()
                            .child(i18n.t("sidebar.host_packages.columns.installed")),
                    )
                    .child(
                        div()
                            .flex_none()
                            .w(px(HOST_PACKAGE_MANAGER_COLUMN_WIDTH))
                            .truncate()
                            .child(i18n.t("sidebar.host_packages.columns.manager")),
                    )
                    .child(
                        div()
                            .flex_none()
                            .w(px(HOST_PACKAGE_VERSION_COLUMN_WIDTH))
                            .truncate()
                            .child(i18n.t("sidebar.host_packages.columns.candidate")),
                    )
                    .child(
                        div()
                            .flex_none()
                            .w(px(HOST_PACKAGE_SERVICE_COLUMN_WIDTH))
                            .truncate()
                            .child(i18n.t("sidebar.host_packages.columns.service")),
                    )
            })
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_host_package_row(
        &self,
        connection_id: &str,
        index: usize,
        entry: Option<ResourcePackageEntry>,
        show_context_columns: bool,
        tokens: &ThemeTokens,
        i18n: &I18n,
        mono_font_family: SharedString,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(entry) = entry else {
            return div().into_any_element();
        };
        let expanded = self.package_expanded_index() == Some(index);
        let theme = tokens.ui;
        let status = host_package_status_display(i18n, &entry.status);
        let installed = {
            let installed = host_package_blank_dash(&entry.installed_version);
            // The candidate column is hidden on a narrow sidebar, so an
            // upgradable row carries its target version inline.
            let candidate = entry.candidate_version.trim();
            if entry.status == "upgradable" && !candidate.is_empty() {
                format!("{installed} → {candidate}")
            } else {
                installed
            }
        };
        let candidate = host_package_blank_dash(&entry.candidate_version);
        let manager = host_package_blank_dash(&entry.manager);
        let service = host_package_service_label(&entry);

        div()
            .id(host_tools_row_id(
                "host-package-row",
                connection_id,
                entry.id.clone(),
            ))
            .w_full()
            .min_w_0()
            .border_b_1()
            .border_color(rgba((theme.border << 8) | MONITOR_BORDER_ALPHA))
            .cursor_pointer()
            .hover(|row| row.bg(rgb(theme.bg_hover)))
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .h(px(host_scaled_px(
                        tokens,
                        HOST_PACKAGE_TABLE_MAIN_ROW_HEIGHT,
                    )))
                    .px_3()
                    .flex()
                    .items_center()
                    .gap_2()
                    // Package name is the identity column. Keep it as a
                    // first-level flex child; metadata/actions must not be
                    // able to collapse this into the classic `...` regression.
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .text_size(px(tokens.metrics.ui_text_xs))
                            .text_color(rgb(theme.text))
                            .font_family(mono_font_family.clone())
                            .child(host_package_blank_dash(&entry.name)),
                    )
                    .child(
                        div()
                            .flex_none()
                            .when(show_context_columns, |col| {
                                col.w(px(HOST_PACKAGE_STATUS_COLUMN_WIDTH))
                            })
                            .when(!show_context_columns, |col| col.max_w(px(120.0)))
                            .truncate()
                            .text_size(px(tokens.metrics.ui_text_2xs))
                            .text_color(rgb(host_package_status_color(
                                &entry.status,
                                theme.text_muted,
                            )))
                            .font_family(mono_font_family.clone())
                            .child(status),
                    )
                    .when(show_context_columns, |row| {
                        row.child(
                            div()
                                .flex_none()
                                .w(px(HOST_PACKAGE_VERSION_COLUMN_WIDTH))
                                .truncate()
                                .text_size(px(tokens.metrics.ui_text_2xs))
                                .text_color(rgb(theme.text_muted))
                                .font_family(mono_font_family.clone())
                                .child(installed),
                        )
                        .child(
                            div()
                                .flex_none()
                                .w(px(HOST_PACKAGE_MANAGER_COLUMN_WIDTH))
                                .truncate()
                                .text_size(px(tokens.metrics.ui_text_2xs))
                                .text_color(rgb(theme.text_muted))
                                .font_family(mono_font_family.clone())
                                .child(manager),
                        )
                        .child(
                            div()
                                .flex_none()
                                .w(px(HOST_PACKAGE_VERSION_COLUMN_WIDTH))
                                .truncate()
                                .text_size(px(tokens.metrics.ui_text_2xs))
                                .text_color(rgb(theme.text_muted))
                                .font_family(mono_font_family.clone())
                                .child(candidate.clone()),
                        )
                        .child(
                            div()
                                .flex_none()
                                .w(px(HOST_PACKAGE_SERVICE_COLUMN_WIDTH))
                                .truncate()
                                .text_size(px(tokens.metrics.ui_text_2xs))
                                .text_color(rgb(theme.text_muted))
                                .font_family(mono_font_family.clone())
                                .child(service.clone()),
                        )
                    }),
            )
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .px_3()
                    .pb_2()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .text_size(px(tokens.metrics.ui_text_2xs))
                            .text_color(rgb(theme.text_muted))
                            .font_family(mono_font_family.clone())
                            .child(host_package_meta_label(i18n, &entry, show_context_columns)),
                    )
                    .child(self.render_host_package_inline_actions(
                        connection_id,
                        &entry,
                        tokens,
                        i18n,
                        cx,
                    )),
            )
            .when(expanded, |row| {
                row.child(Self::render_host_package_detail(
                    &entry,
                    tokens,
                    i18n,
                    mono_font_family,
                ))
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |host_tools, _event, _window, cx| {
                    // Expansion changes only Entity-owned list presentation.
                    host_tools.toggle_package_expanded(index, cx);
                    cx.stop_propagation();
                }),
            )
            .into_any_element()
    }

    fn render_host_package_inline_actions(
        &self,
        connection_id: &str,
        entry: &ResourcePackageEntry,
        tokens: &ThemeTokens,
        i18n: &I18n,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = tokens.ui;
        let package_name = entry.name.clone();
        let inspect_connection_id = connection_id.to_string();
        let inspect_manager = entry.manager.clone();
        // Winget stores the package identifier in the repository column; the
        // display name alone may match several packages or none.
        let inspect_package_name =
            if entry.manager == "winget" && !entry.repository.trim().is_empty() {
                entry.repository.clone()
            } else if entry.manager == "brew" {
                entry.id.clone()
            } else {
                entry.name.clone()
            };
        let inspect_title = format!(
            "{}: {}",
            i18n.t("sidebar.host_packages.inspect_title"),
            entry.name
        );
        let inspect_opened_notice = i18n
            .t("sidebar.host_packages.toast.inspect_opened")
            .replace("{{name}}", &entry.name);
        let inspect_missing_notice = i18n.t("sidebar.host_tools_polling.terminal_failed");
        // Winget keeps the identifier in the repository column; apt rows put the
        // suite there (`jammy-updates`), so other managers are addressed by name.
        let package_id = if entry.manager == "winget" && !entry.repository.trim().is_empty() {
            entry.repository.clone()
        } else if entry.manager == "brew" {
            entry.id.clone()
        } else {
            entry.name.clone()
        };
        let copy_package_id = package_id.clone();
        let upgrade_connection_id = connection_id.to_string();
        let upgrade_manager = entry.manager.clone();
        let upgrade_package_id = package_id.clone();
        let upgrade_title = format!(
            "{}: {}",
            i18n.t("sidebar.host_packages.actions.upgrade"),
            entry.name
        );
        let upgrade_opened_notice = i18n
            .t("sidebar.host_packages.toast.upgrade_opened")
            .replace("{{name}}", &entry.name);
        let upgrade_missing_notice = i18n.t("sidebar.host_tools_polling.terminal_failed");
        let can_upgrade =
            matches!(entry.manager.as_str(), "winget" | "brew") && entry.status == "upgradable";
        let uninstall_request = HostPackageUninstallRequest {
            connection_id: connection_id.to_string(),
            manager: entry.manager.clone(),
            package_id,
            package_name: entry.name.clone(),
        };
        let can_uninstall = matches!(entry.manager.as_str(), "winget" | "brew");
        div()
            .flex_none()
            .flex()
            .items_center()
            .justify_end()
            .gap(px(4.0))
            .child(host_tools_tooltip_icon_button(
                tokens,
                "lucide/hash.svg",
                12.0,
                rgb(theme.text),
                oxideterm_gpui_ui::button::IconButtonOptions {
                    size: 22.0,
                    has_background: true,
                    background: Some(rgb(theme.bg_hover)),
                    hover_background: Some(rgb(theme.bg_panel)),
                    idle_opacity: 1.0,
                    ..oxideterm_gpui_ui::button::IconButtonOptions::compact(22.0)
                },
                i18n.t("sidebar.host_packages.actions.copy_id"),
                "host-package-copy-id",
                true,
                cx.listener(move |host_tools, _event, _window, cx| {
                    host_tools.copy_host_package_id(copy_package_id.clone(), cx);
                    cx.stop_propagation();
                }),
            ))
            .child(host_tools_tooltip_icon_button(
                tokens,
                "lucide/copy.svg",
                12.0,
                rgb(theme.text),
                oxideterm_gpui_ui::button::IconButtonOptions {
                    size: 22.0,
                    has_background: true,
                    background: Some(rgb(theme.bg_hover)),
                    hover_background: Some(rgb(theme.bg_panel)),
                    idle_opacity: 1.0,
                    ..oxideterm_gpui_ui::button::IconButtonOptions::compact(22.0)
                },
                i18n.t("sidebar.host_packages.actions.copy_name"),
                "host-package-copy-name",
                true,
                cx.listener(move |host_tools, _event, _window, cx| {
                    host_tools.copy_host_package_name(package_name.clone(), cx);
                    cx.stop_propagation();
                }),
            ))
            .when(can_uninstall, |actions| {
                actions.child(host_tools_tooltip_icon_button(
                    tokens,
                    "lucide/trash-2.svg",
                    12.0,
                    rgb(MONITOR_RED),
                    oxideterm_gpui_ui::button::IconButtonOptions {
                        size: 22.0,
                        has_background: true,
                        background: Some(rgba((MONITOR_RED << 8) | MONITOR_TINT_ALPHA)),
                        hover_background: Some(rgba((MONITOR_RED << 8) | 0x30)),
                        idle_opacity: 1.0,
                        ..oxideterm_gpui_ui::button::IconButtonOptions::compact(22.0)
                    },
                    i18n.t("sidebar.host_packages.actions.uninstall"),
                    "host-package-row-uninstall",
                    true,
                    cx.listener({
                        let request = uninstall_request.clone();
                        move |host_tools, _event, _window, cx| {
                            host_tools.open_package_uninstall_confirm(request.clone(), cx);
                            cx.stop_propagation();
                        }
                    }),
                ))
            })
            .when(can_upgrade, |actions| {
                actions.child(host_tools_tooltip_icon_button(
                    tokens,
                    "lucide/download.svg",
                    12.0,
                    rgb(theme.text),
                    oxideterm_gpui_ui::button::IconButtonOptions {
                        size: 22.0,
                        has_background: true,
                        background: Some(rgb(theme.bg_hover)),
                        hover_background: Some(rgb(theme.bg_panel)),
                        idle_opacity: 1.0,
                        ..oxideterm_gpui_ui::button::IconButtonOptions::compact(22.0)
                    },
                    i18n.t("sidebar.host_packages.actions.upgrade"),
                    "host-package-row-upgrade",
                    true,
                    cx.listener({
                        move |host_tools, _event, window, cx| {
                            host_tools.dispatch_host_package_upgrade_terminal(
                                upgrade_connection_id.clone(),
                                upgrade_manager.clone(),
                                upgrade_package_id.clone(),
                                upgrade_title.clone(),
                                upgrade_opened_notice.clone(),
                                upgrade_missing_notice.clone(),
                                window,
                                cx,
                            );
                            cx.stop_propagation();
                        }
                    }),
                ))
            })
            .child(host_tools_tooltip_icon_button(
                tokens,
                "lucide/terminal.svg",
                12.0,
                rgb(theme.text),
                oxideterm_gpui_ui::button::IconButtonOptions {
                    size: 22.0,
                    has_background: true,
                    background: Some(rgb(theme.bg_hover)),
                    hover_background: Some(rgb(theme.bg_panel)),
                    idle_opacity: 1.0,
                    ..oxideterm_gpui_ui::button::IconButtonOptions::compact(22.0)
                },
                i18n.t("sidebar.host_packages.actions.inspect"),
                "host-package-row-inspect",
                true,
                cx.listener({
                    move |host_tools, _event, window, cx| {
                        host_tools.dispatch_host_package_inspect_terminal(
                            inspect_connection_id.clone(),
                            inspect_manager.clone(),
                            inspect_package_name.clone(),
                            inspect_title.clone(),
                            inspect_opened_notice.clone(),
                            inspect_missing_notice.clone(),
                            window,
                            cx,
                        );
                        cx.stop_propagation();
                    }
                }),
            ))
            .into_any_element()
    }

    fn render_host_package_detail(
        entry: &ResourcePackageEntry,
        tokens: &ThemeTokens,
        i18n: &I18n,
        mono_font_family: SharedString,
    ) -> AnyElement {
        let theme = tokens.ui;
        div()
            .id("host-packages-detail-scroll")
            .mx_3()
            .mb_2()
            .rounded(px(tokens.radii.md))
            .border_1()
            .border_color(rgba((theme.border << 8) | MONITOR_BORDER_ALPHA))
            .bg(rgb(theme.bg_panel))
            .restrict_scroll_to_axis()
            .overflow_x_scrollbar()
            .child(
                div()
                    .p_3()
                    .min_w(px(700.0))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .font_family(mono_font_family)
                    .text_size(px(tokens.metrics.ui_text_2xs))
                    .text_color(rgb(theme.text))
                    .child(format!(
                        "{}: {}",
                        i18n.t("sidebar.host_packages.columns.package"),
                        host_package_blank_dash(&entry.name)
                    ))
                    .child(format!(
                        "{}: {}",
                        i18n.t("sidebar.host_packages.columns.status"),
                        host_package_status_display(i18n, &entry.status)
                    ))
                    .child(format!(
                        "{}: {}",
                        i18n.t("sidebar.host_packages.columns.manager"),
                        host_package_blank_dash(&entry.manager)
                    ))
                    .child(format!(
                        "{}: {}",
                        i18n.t("sidebar.host_packages.columns.installed"),
                        host_package_blank_dash(&entry.installed_version)
                    ))
                    .child(format!(
                        "{}: {}",
                        i18n.t("sidebar.host_packages.columns.candidate"),
                        host_package_blank_dash(&entry.candidate_version)
                    ))
                    .child(format!(
                        "{}: {}",
                        i18n.t("sidebar.host_packages.columns.arch"),
                        host_package_blank_dash(&entry.arch)
                    ))
                    .child(format!(
                        "{}: {}",
                        i18n.t("sidebar.host_packages.columns.repository"),
                        host_package_blank_dash(&entry.repository)
                    ))
                    .child(format!(
                        "{}: {}",
                        i18n.t("sidebar.host_packages.columns.service"),
                        host_package_service_label(entry)
                    ))
                    .child(format!(
                        "{}: {}",
                        i18n.t("sidebar.host_packages.columns.owner_paths"),
                        host_package_owner_paths_label(entry)
                    ))
                    .child(format!(
                        "{}: {}",
                        i18n.t("sidebar.host_packages.columns.source"),
                        host_package_blank_dash(&entry.source)
                    ))
                    .child(div().pt_2().whitespace_nowrap().child(format!(
                        "{}: {}",
                        i18n.t("sidebar.host_packages.columns.summary"),
                        host_package_blank_dash(&entry.summary)
                    ))),
            )
            .into_any_element()
    }

    fn sync_host_package_list_state(&self, rows: &[ResourcePackageEntry], selected_id: &str) {
        let expanded = self.package_expanded_index();
        let signatures = rows
            .iter()
            .enumerate()
            .map(|(index, row)| {
                expandable_row_signature(package_row_signature(row), expanded == Some(index))
            })
            .collect::<Vec<_>>();
        // Expansion changes one row's height, so it stays out of the identity:
        // a new identity resets the list and drops the user's scroll offset.
        let identity = format!(
            "host-packages:{selected_id}:{}:{}",
            self.ui.host_package_search_query,
            self.package_filter() as u8
        );
        self.sync_package_list_signatures(&identity, &signatures);
    }

    fn open_package_uninstall_confirm(
        &mut self,
        request: HostPackageUninstallRequest,
        cx: &mut Context<Self>,
    ) {
        HostToolConfirmState::open(&mut self.host_packages.pending_confirm, request);
        cx.notify();
    }

    pub fn package_confirm_label(&self) -> Option<(&str, oxideterm_gpui_ui::motion::ExitPhase)> {
        self.host_packages
            .pending_confirm
            .as_ref()
            .map(|state| (state.request.package_name.as_str(), state.presence.phase()))
    }

    pub(crate) fn package_confirm_view(
        &self,
    ) -> Option<(
        HostPackageUninstallRequest,
        oxideterm_gpui_ui::motion::ExitPhase,
    )> {
        self.host_packages
            .pending_confirm
            .as_ref()
            .map(|state| (state.request.clone(), state.presence.phase()))
    }

    pub fn package_confirm_is_open(&self) -> bool {
        self.host_packages.pending_confirm.is_some()
    }

    /// Keeps the request mounted until the current exit generation completes.
    pub fn begin_package_confirm_exit(&mut self, delay: Duration, cx: &mut Context<Self>) -> bool {
        let Some(generation) = self
            .host_packages
            .pending_confirm
            .as_mut()
            .and_then(|state| state.presence.begin_exit())
        else {
            return false;
        };
        if delay.is_zero() {
            self.host_packages.pending_confirm = None;
            cx.notify();
            return true;
        }
        cx.spawn(async move |weak, cx| {
            cx.background_executor().timer(delay).await;
            let _ = weak.update(cx, |entity, cx| {
                if entity
                    .host_packages
                    .pending_confirm
                    .as_ref()
                    .is_some_and(|state| state.presence.finish_exit(generation))
                {
                    entity.host_packages.pending_confirm = None;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
        true
    }

    pub fn confirm_package_uninstall_in_terminal(
        &mut self,
        i18n: &I18n,
        exit_delay: Duration,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((request, _)) = self.package_confirm_view() else {
            return;
        };
        if !self.begin_package_confirm_exit(exit_delay, cx) {
            return;
        }
        let title = format!(
            "{}: {}",
            i18n.t("sidebar.host_packages.actions.uninstall"),
            request.package_name
        );
        let opened_notice = i18n
            .t("sidebar.host_packages.toast.uninstall_opened")
            .replace("{{name}}", &request.package_name);
        let missing_notice = i18n.t("sidebar.host_tools_polling.terminal_failed");
        self.dispatch_host_package_uninstall_terminal(
            request,
            title,
            opened_notice,
            missing_notice,
            window,
            cx,
        );
    }

    /// The confirmed request moves into the same one-shot terminal boundary the
    /// update action uses, so the progress output stays visible to the user.
    #[allow(clippy::too_many_arguments)]
    fn dispatch_host_package_uninstall_terminal(
        &mut self,
        request: HostPackageUninstallRequest,
        title: String,
        opened_notice: String,
        missing_notice: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(os_type) = self.connection_os_type(&request.connection_id) else {
            cx.emit(HostToolsEvent::ShowNotice(
                HostToolsNotice::PackageUninstallUnsupported {
                    manager: host_package_blank_dash(&request.manager),
                },
            ));
            return;
        };
        let command = match build_package_uninstall_command(
            &os_type,
            &request.manager,
            &request.package_id,
        ) {
            Ok(command) => command.command,
            Err(_) => {
                cx.emit(HostToolsEvent::ShowNotice(
                    HostToolsNotice::PackageUninstallUnsupported {
                        manager: host_package_blank_dash(&request.manager),
                    },
                ));
                return;
            }
        };
        self.open_host_package_terminal(
            request.connection_id,
            command,
            title,
            opened_notice,
            missing_notice,
            window,
            cx,
        );
    }

    fn copy_host_package_id(&mut self, package_id: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(package_id.clone()));
        cx.emit(HostToolsEvent::ShowNotice(
            HostToolsNotice::PackageIdCopied { package_id },
        ));
    }

    fn copy_host_package_name(&mut self, package_name: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(package_name.clone()));
        cx.emit(HostToolsEvent::ShowNotice(
            HostToolsNotice::PackageNameCopied { package_name },
        ));
    }

    #[allow(clippy::too_many_arguments)]
    fn dispatch_host_package_upgrade_terminal(
        &mut self,
        connection_id: String,
        manager: String,
        package_id: String,
        title: String,
        opened_notice: String,
        missing_notice: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let os_type = self
            .connection_os_type(&connection_id)
            .unwrap_or_else(|| "Unknown".to_string());
        let command = match build_package_upgrade_command(&os_type, &manager, &package_id) {
            Ok(command) => command.command,
            Err(_) => {
                cx.emit(HostToolsEvent::ShowNotice(
                    HostToolsNotice::PackageUpgradeUnsupported { manager },
                ));
                return;
            }
        };
        self.open_host_package_terminal(
            connection_id,
            command,
            title,
            opened_notice,
            missing_notice,
            window,
            cx,
        );
    }

    /// The fixed package command moves into the shared one-shot terminal
    /// boundary, the same route the details action uses.
    #[allow(clippy::too_many_arguments)]
    fn open_host_package_terminal(
        &mut self,
        connection_id: String,
        command: String,
        title: String,
        opened_notice: String,
        missing_notice: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.dispatch_action(
            Box::new(HostToolsWindowRequest::new(
                HostToolsWindowIntent::OpenExistingNodeTerminal {
                    connection_id,
                    command,
                    title,
                    opened_notice,
                    missing_notice,
                },
            )),
            cx,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn dispatch_host_package_inspect_terminal(
        &mut self,
        connection_id: String,
        manager: String,
        package_name: String,
        title: String,
        opened_notice: String,
        missing_notice: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let command = match self.package_inspect_command(&connection_id, &manager, &package_name) {
            Ok(command) => command,
            Err(_) => {
                cx.emit(HostToolsEvent::ShowNotice(
                    HostToolsNotice::PackageInspectUnsupported {
                        manager: host_package_blank_dash(&manager),
                    },
                ));
                return;
            }
        };
        self.open_host_package_terminal(
            connection_id,
            command,
            title,
            opened_notice,
            missing_notice,
            window,
            cx,
        );
    }
}

fn host_package_blank_dash(value: &str) -> String {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed == "-" {
        "—".to_string()
    } else {
        trimmed.to_string()
    }
}

fn host_package_status_display(i18n: &I18n, status: &str) -> String {
    let key = package_status_label_key(status);
    if key == "sidebar.host_packages.status.unknown" && !status.trim().is_empty() {
        status.trim().to_string()
    } else {
        i18n.t(key)
    }
}

fn host_package_status_color(status: &str, muted_color: u32) -> u32 {
    match status.trim().to_lowercase().as_str() {
        "upgradable" | "outdated" => MONITOR_AMBER,
        "installed" => MONITOR_EMERALD,
        _ => muted_color,
    }
}

fn host_package_service_label(entry: &ResourcePackageEntry) -> String {
    if entry.service_units.is_empty() {
        "—".to_string()
    } else {
        entry.service_units.join(" · ")
    }
}

fn host_package_owner_paths_label(entry: &ResourcePackageEntry) -> String {
    if entry.owner_paths.is_empty() {
        "—".to_string()
    } else {
        entry.owner_paths.join(" · ")
    }
}

fn host_package_meta_label(
    i18n: &I18n,
    entry: &ResourcePackageEntry,
    show_context_columns: bool,
) -> String {
    if show_context_columns {
        return format!(
            "{} · {}",
            i18n.t("sidebar.host_packages.columns.source"),
            host_package_blank_dash(&entry.source)
        );
    }
    // In compact sidebar mode, manager and version move onto the secondary line
    // so the package name and status keep the full primary row.
    let mut parts = Vec::new();
    let manager = entry.manager.trim();
    if !manager.is_empty() && manager != "-" {
        parts.push(manager.to_string());
    }
    let installed = entry.installed_version.trim();
    let candidate = entry.candidate_version.trim();
    if entry.status == "upgradable" && !candidate.is_empty() {
        let from = if installed.is_empty() || installed == "-" {
            "—"
        } else {
            installed
        };
        parts.push(format!("{from} → {candidate}"));
    } else if !installed.is_empty() && installed != "-" {
        parts.push(installed.to_string());
    }
    if !entry.repository.trim().is_empty() && entry.repository.trim() != "-" {
        parts.push(entry.repository.trim().to_string());
    } else if !entry.summary.trim().is_empty() {
        parts.push(entry.summary.trim().to_string());
    } else if !entry.arch.trim().is_empty() && entry.arch.trim() != "-" {
        parts.push(entry.arch.trim().to_string());
    }
    if parts.is_empty() {
        "—".to_string()
    } else {
        parts.join(" · ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;

    #[cfg(not(target_family = "wasm"))]
    #[gpui::test]
    fn package_failure_centers_the_hint_and_command_only_after_expansion(cx: &mut TestAppContext) {
        use crate::delivery::HostToolsReliableDelivery;
        use crate::health::snapshot::SnapshotDetails;

        struct Packages(gpui::Entity<HostToolsEntity>);
        impl gpui::Render for Packages {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let text = HostToolsText::new(|_, _, _, label, _, _| {
                    assert!(!label.contains("synthetic"));
                    div()
                        .debug_selector(|| label.clone())
                        .child(label)
                        .into_any_element()
                });
                self.0.update(cx, |host, cx| {
                    let snapshot = host.package_snapshot_for("alpha").unwrap();
                    host.render_host_package_list(
                        snapshot.entries.clone(),
                        host.package_snapshot_in_flight(),
                        snapshot.status.clone(),
                        "alpha",
                        360.,
                        &oxideterm_theme::default_tokens(),
                        &I18n::new(oxideterm_i18n::Locale::ZhCn),
                        "monospace".into(),
                        &text,
                        cx,
                    )
                })
            }
        }

        let (tx, rx) = tokio::sync::mpsc::channel(1);
        let host = cx.new(|cx| HostToolsEntity::new(tx, rx, SshConnectionRegistry::default(), cx));
        host.update(cx, |host, cx| {
            host.select_tool(ContextSidebarTool::Packages, cx);
            host.select_connection("alpha".into(), None, cx);
            let request = HostPackageSnapshotRequest {
                connection_id: "alpha".into(),
                feedback: HostSnapshotFeedback::Silent,
                failure_fallback: "无法获取软件包列表".into(),
            };
            host.host_packages.running = Some(request.clone());
            host.host_packages.snapshot_in_flight = true;
            let mut details = SnapshotDetails::default();
            details.ssh.channel = Some(oxideterm_ssh::SshCommandChannel::PtyShell);
            host.reliable_delivery_tx
                .send_observed(
                    details,
                    HostToolsReliableDelivery::PackageSnapshot(HostPackageSnapshotDelivery {
                        request,
                        result: Ok(HostCommandOutput {
                            stdout: concat!(
                                "===PACKAGES===\r\nMANAGER\tyum\ttrue\trpm\r\n",
                                "__OXIDE_PACKAGE_ERROR__\tyum\t1\tcache_missing\r\n",
                                "===PACKAGES_END===\r\n"
                            )
                            .into(),
                            stderr: "token=synthetic".into(),
                            exit_code: Some(0),
                            truncated: false,
                        }),
                    }),
                )
                .unwrap();
        });
        cx.run_until_parked();
        let (_, window) = cx.add_window_view(|_, cx| {
            cx.observe(&host, |_, _, cx| cx.notify()).detach();
            Packages(host.clone())
        });
        window.simulate_resize(gpui::size(px(360.), px(420.)));
        window.update(|w, app| w.draw(app).clear(app));
        let hint = "没有可用的软件源缓存。请联系管理员更新缓存后再刷新。";
        let command = "yum --cacheonly check-update -q";
        assert!(window.debug_bounds("无法获取软件包列表").is_some());
        assert!(window.debug_bounds(hint).is_none());
        assert!(window.debug_bounds(command).is_none());
        let toggle = window.debug_bounds("host-tool-failure-toggle").unwrap();
        window.simulate_click(toggle.center(), gpui::Modifiers::default());
        assert!(window.debug_bounds(hint).is_some());
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        host.update(window, |host, cx| {
            for visibility in [
                HostToolsVisibility::Hidden,
                HostToolsVisibility::VisibleSidebar,
            ] {
                host.apply_monitoring_settings(
                    visibility,
                    host.global_monitoring().clone(),
                    Default::default(),
                    runtime.handle().clone(),
                    cx,
                );
            }
            cx.notify();
        });
        window.update(|w, app| w.draw(app).clear(app));
        assert!(window.debug_bounds(hint).is_none());
        let toggle = window.debug_bounds("host-tool-failure-toggle").unwrap();
        window.simulate_click(toggle.center(), gpui::Modifiers::default());
        let body = window.debug_bounds("host-tool-failure").unwrap();
        let hint = window.debug_bounds(hint).unwrap();
        let command = window.debug_bounds(command).unwrap();
        let status = window
            .debug_bounds("带 PTY 的 Shell · 执行采集命令 · 命令退出码为 1")
            .unwrap();
        assert!(hint.bottom() < command.top() && command.bottom() <= status.top());
        for line in [hint, command, status] {
            assert!((line.center().x - body.center().x).abs() <= px(1.));
            assert!(line.left() >= body.left() && line.right() <= body.right());
        }
    }

    #[cfg(not(target_family = "wasm"))]
    #[gpui::test]
    fn package_warning_keeps_usable_entries_and_redacts_host_output(cx: &mut TestAppContext) {
        let (tx, rx) = tokio::sync::mpsc::channel(1);
        let host = cx.new(|cx| HostToolsEntity::new(tx, rx, SshConnectionRegistry::default(), cx));
        host.update(cx, |host, cx| {
            host.select_tool(ContextSidebarTool::Packages, cx);
            host.select_connection("alpha".into(), None, cx);
            host.select_package_filter(PackageFilter::Brew, cx);
            for warning in ["__OXIDE_PACKAGE_WARNING__\tcask permission denied token=synthetic\n", ""] {
                let request = HostPackageSnapshotRequest {
                    connection_id: "alpha".into(),
                    feedback: HostSnapshotFeedback::Silent,
                    failure_fallback: "Unable to load packages".into(),
                };
                host.host_packages.running = Some(request.clone());
                host.finish_host_packages_snapshot(
                    HostPackageSnapshotDelivery {
                        request,
                        result: Ok(HostCommandOutput {
                            stdout: format!(
                                "===PACKAGES===\nMANAGER\tbrew\ttrue\tbrew\nBREW_INSTALLED\tformula\tinstalled\t1.0\n{warning}===PACKAGES_END===\n"
                            ),
                            stderr: String::new(),
                            exit_code: Some(0),
                            truncated: false,
                        }),
                    },
                    Default::default(),
                    cx,
                );
                let snapshot = host.package_snapshot_for("alpha").unwrap();
                assert_eq!(snapshot.entries[0].id, "brew:formula:installed");
                assert_eq!(host.package_filter(), PackageFilter::Brew);
                if warning.is_empty() {
                    assert!(matches!(snapshot.status, ResourcePackageStatus::Available { .. }));
                    assert!(!host.host_packages.details.failed());
                } else {
                    assert_eq!(snapshot.status, ResourcePackageStatus::Error {
                        message: "Unable to load packages".into()
                    });
                    assert_eq!(
                        host.host_packages.details.description(&I18n::new(oxideterm_i18n::Locale::En)),
                        "Running the query · Permission denied"
                    );
                }
            }
        });
    }

    #[gpui::test]
    fn package_copy_stays_in_entity_and_emits_structured_notice(cx: &mut TestAppContext) {
        let (profiler_update_tx, profiler_update_rx) = tokio::sync::mpsc::channel(1);
        let entity = cx.new(|cx| {
            HostToolsEntity::new(
                profiler_update_tx,
                profiler_update_rx,
                SshConnectionRegistry::default(),
                cx,
            )
        });
        let mut events = cx.events(&entity);

        entity.update(cx, |host_tools, cx| {
            host_tools.copy_host_package_name("oxideterm-package".to_string(), cx);
        });

        assert_eq!(
            cx.read_from_clipboard().and_then(|item| item.text()),
            Some("oxideterm-package".to_string())
        );
        assert_eq!(
            events.try_recv().unwrap(),
            HostToolsEvent::ShowNotice(HostToolsNotice::PackageNameCopied {
                package_name: "oxideterm-package".to_string(),
            })
        );
    }
}
