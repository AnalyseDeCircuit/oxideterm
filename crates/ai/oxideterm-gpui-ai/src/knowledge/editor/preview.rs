mod prose;
use super::*;
use oxideterm_gpui_editor::{EditorScrollAnchor, EditorScrollOrigin, EditorViewportChanged};
use oxideterm_gpui_markdown::scroll_sync::SourceAnchor;
use oxideterm_gpui_ui::{
    ScrollableElement,
    context_menu::{
        clamp_context_menu_position, context_menu_action, context_menu_event_boundary,
        context_menu_item_height_estimate, context_menu_separator_height_estimate,
    },
    dropdown_menu::{
        DropdownMenuItemKind, dropdown_menu_content, dropdown_menu_item,
        dropdown_menu_item_with_icon, dropdown_menu_separator, dropdown_menu_shortcut,
    },
    modal::{TAURI_POPOVER_LAYER_PRIORITY, overlay_content_boundary, popover_backdrop},
    select::select_anchor_probe,
};
use prose::paragraph_edit;

const KNOWLEDGE_FORMAT_MENU_GAP: f32 = 4.0;
const KNOWLEDGE_FORMAT_MENU_VIEWPORT_PADDING: f32 = 8.0;
const KNOWLEDGE_FORMAT_HEADING_MENU_WIDTH: f32 = 180.0;
const KNOWLEDGE_FORMAT_LIST_MENU_WIDTH: f32 = 184.0;
const KNOWLEDGE_FORMAT_INSERT_MENU_WIDTH: f32 = 196.0;

impl KnowledgeDocumentEditor {
    pub fn set_cache_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.cache_visible == visible {
            return;
        }
        self.cache_visible = visible;
        if !visible {
            self.format_menu = None;
        }
        self.sync_render_caches(cx);
    }

    pub(super) fn sync_render_caches(&mut self, cx: &mut Context<Self>) {
        let source = self.cache_visible && self.mode != KnowledgeEditorMode::Preview;
        self.editor
            .update(cx, |editor, cx| editor.set_render_cache_active(source, cx));
        if !self.cache_visible || self.mode == KnowledgeEditorMode::Source {
            self.preview_task = None;
            self.preview_timer = None;
            self.preview_running = false;
            self.preview_document = None;
            self.preview_source_draft = None;
            self.preview_scroll.release_document_cache();
            self.preview_navigation.release_targets();
        } else if self.is_markdown && self.preview_document.is_none() {
            self.load_preview(cx);
        }
    }

    pub(super) fn render_source_toolbar(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .w_full()
            .h(px(KNOWLEDGE_FORMAT_TOOLBAR_HEIGHT))
            .flex_none()
            .min_w_0()
            .overflow_x_scrollbar()
            .border_b_1()
            .border_color(rgb(self.tokens.ui.border))
            .child(
                div()
                    .h_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(2.0))
                    .px(px(12.0))
                    .child(self.render_format_button(
                        "knowledge-format-undo",
                        LucideIcon::Undo2,
                        self.labels.format_undo.clone(),
                        KnowledgeFormatAction::Undo,
                        cx,
                    ))
                    .child(self.render_format_button(
                        "knowledge-format-redo",
                        LucideIcon::Redo2,
                        self.labels.format_redo.clone(),
                        KnowledgeFormatAction::Redo,
                        cx,
                    ))
                    .child(self.render_format_separator())
                    .child(self.render_format_dropdown_trigger(
                        "knowledge-format-heading-menu",
                        KnowledgeFormatMenu::Heading,
                        LucideIcon::Heading,
                        self.labels.format_heading.clone(),
                        cx,
                    ))
                    .child(self.render_format_separator())
                    .child(self.render_format_button(
                        "knowledge-format-bold",
                        LucideIcon::Bold,
                        self.labels.format_bold.clone(),
                        KnowledgeFormatAction::Bold,
                        cx,
                    ))
                    .child(self.render_format_button(
                        "knowledge-format-italic",
                        LucideIcon::Italic,
                        self.labels.format_italic.clone(),
                        KnowledgeFormatAction::Italic,
                        cx,
                    ))
                    .child(self.render_format_button(
                        "knowledge-format-strike",
                        LucideIcon::Strikethrough,
                        self.labels.format_strike.clone(),
                        KnowledgeFormatAction::Strike,
                        cx,
                    ))
                    .child(self.render_format_button(
                        "knowledge-format-code",
                        LucideIcon::Code,
                        self.labels.format_inline_code.clone(),
                        KnowledgeFormatAction::InlineCode,
                        cx,
                    ))
                    .child(self.render_format_separator())
                    .child(self.render_format_dropdown_trigger(
                        "knowledge-format-list-menu",
                        KnowledgeFormatMenu::List,
                        LucideIcon::List,
                        self.labels.format_list.clone(),
                        cx,
                    ))
                    .child(self.render_format_button(
                        "knowledge-format-quote",
                        LucideIcon::Quote,
                        self.labels.format_quote.clone(),
                        KnowledgeFormatAction::Quote,
                        cx,
                    ))
                    .child(self.render_format_button(
                        "knowledge-format-code-block",
                        LucideIcon::SquareCode,
                        self.labels.format_code_block.clone(),
                        KnowledgeFormatAction::CodeBlock,
                        cx,
                    ))
                    .child(self.render_format_separator())
                    .child(self.render_format_button(
                        "knowledge-format-link",
                        LucideIcon::Link2,
                        self.labels.format_link.clone(),
                        KnowledgeFormatAction::Link,
                        cx,
                    ))
                    .child(self.render_format_button(
                        "knowledge-format-image",
                        LucideIcon::Image,
                        self.labels.format_image.clone(),
                        KnowledgeFormatAction::Image,
                        cx,
                    ))
                    .child(self.render_format_dropdown_trigger(
                        "knowledge-format-insert-menu",
                        KnowledgeFormatMenu::Insert,
                        LucideIcon::Plus,
                        self.labels.format_insert.clone(),
                        cx,
                    )),
            )
            .into_any_element()
    }

    fn render_format_dropdown_trigger(
        &self,
        id: &'static str,
        menu: KnowledgeFormatMenu,
        icon: LucideIcon,
        tooltip: String,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tokens = self.tokens;
        let open = self.format_menu == Some(menu);
        let icon_color = rgb(if open {
            tokens.ui.accent
        } else {
            tokens.ui.text_muted
        });
        let modern = tokens.is_modern_shell();
        let hover_bg = if open {
            rgba((tokens.ui.accent << 8) | 0x24)
        } else if modern {
            oxideterm_gpui_ui::control_soft_hover_color(&tokens)
        } else {
            rgba((tokens.ui.bg_hover << 8) | 0x99)
        };
        let surface = cx.entity().downgrade();
        let trigger = div()
            .id(id)
            .h(px(KNOWLEDGE_FORMAT_BUTTON_SIZE))
            .px(px(5.0))
            .rounded(px(if modern {
                tokens.radii.modern_row()
            } else {
                tokens.radii.sm
            }))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .gap(px(2.0))
            .cursor_pointer()
            .role(gpui::Role::Button)
            .aria_label(tooltip.clone())
            .when(open, |button| {
                button.bg(rgba((tokens.ui.accent << 8) | 0x1a))
            })
            .hover(move |style| style.bg(hover_bg))
            .tooltip(move |_window, cx| {
                oxideterm_gpui_ui::tooltip::tooltip_view(tokens, tooltip.clone(), None, cx)
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _event, _window, cx| {
                    this.toggle_format_menu(menu, cx);
                    cx.stop_propagation();
                }),
            )
            .child(
                svg()
                    .path(icon.path())
                    .size(px(KNOWLEDGE_FORMAT_ICON_SIZE))
                    .text_color(icon_color),
            )
            .child(
                svg()
                    .path(LucideIcon::ChevronDown.path())
                    .size(px(10.0))
                    .text_color(icon_color),
            );

        // Keep trigger bounds warm so each dropdown anchors accurately on first click.
        select_anchor_probe(menu.anchor_id(), trigger, move |anchor, _window, cx| {
            let _ = surface.update(cx, |this, cx| {
                let slot = &mut this.format_menu_anchors[menu.index()];
                if slot.replace(anchor) != Some(anchor) && this.format_menu == Some(menu) {
                    cx.notify();
                }
            });
        })
        .into_any_element()
    }

    pub(super) fn render_format_menu_overlay(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let menu = self.format_menu?;
        if !self.is_markdown || self.mode == KnowledgeEditorMode::Preview {
            return None;
        }
        let anchor = self.format_menu_anchors[menu.index()]?;
        let item_h = context_menu_item_height_estimate(&self.tokens);
        let sep_h = context_menu_separator_height_estimate(&self.tokens);
        let pad = self.tokens.metrics.ui_menu_padding * 2.0;

        let (width, estimated_height, content, motion_id) = match menu {
            KnowledgeFormatMenu::Heading => (
                KNOWLEDGE_FORMAT_HEADING_MENU_WIDTH,
                item_h * 6.0 + pad + 4.0,
                self.render_heading_format_menu(cx),
                "knowledge-format-heading-popover",
            ),
            KnowledgeFormatMenu::List => (
                KNOWLEDGE_FORMAT_LIST_MENU_WIDTH,
                item_h * 3.0 + pad + 4.0,
                self.render_list_format_menu(cx),
                "knowledge-format-list-popover",
            ),
            KnowledgeFormatMenu::Insert => (
                KNOWLEDGE_FORMAT_INSERT_MENU_WIDTH,
                item_h * 4.0 + sep_h + pad + 4.0,
                self.render_insert_format_menu(cx),
                "knowledge-format-insert-popover",
            ),
        };

        let viewport = window.viewport_size();
        let placement = clamp_context_menu_position(
            f32::from(anchor.bounds.left()),
            f32::from(anchor.bounds.bottom()) + KNOWLEDGE_FORMAT_MENU_GAP,
            f32::from(viewport.width),
            f32::from(viewport.height),
            width,
            estimated_height,
            KNOWLEDGE_FORMAT_MENU_VIEWPORT_PADDING,
        );

        Some(
            popover_backdrop()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _event, window, cx| {
                        this.close_format_menu(window, cx);
                        cx.stop_propagation();
                    }),
                )
                .child(
                    gpui::deferred(
                        gpui::anchored()
                            .anchor(gpui::Corner::TopLeft)
                            .position(gpui::point(px(placement.x), px(placement.y)))
                            .position_mode(gpui::AnchoredPositionMode::Window)
                            .child(oxideterm_gpui_ui::motion::popover_zoom_enter(
                                &self.tokens,
                                motion_id,
                                div().child(overlay_content_boundary(content)),
                                -4.0,
                                gpui::point(0.5, 0.0),
                            )),
                    )
                    .with_priority(TAURI_POPOVER_LAYER_PRIORITY),
                )
                .into_any_element(),
        )
    }

    fn render_heading_format_menu(&self, cx: &mut Context<Self>) -> gpui::Div {
        let mut content = context_menu_event_boundary(
            dropdown_menu_content(&self.tokens).w(px(KNOWLEDGE_FORMAT_HEADING_MENU_WIDTH)),
        );
        for level in 1..=6u8 {
            let label = format!("{} {level}", self.labels.format_heading);
            let marker = "#".repeat(usize::from(level));
            let row = dropdown_menu_item(
                &self.tokens,
                label,
                DropdownMenuItemKind::Plain,
                false,
                false,
            )
            .font_weight(match level {
                1 | 2 => gpui::FontWeight::SEMIBOLD,
                3 | 4 => gpui::FontWeight::MEDIUM,
                _ => gpui::FontWeight::NORMAL,
            })
            .child(dropdown_menu_shortcut(&self.tokens, marker));
            content = content.child(context_menu_action(
                row,
                false,
                false,
                cx.listener(move |this, _event, window, cx| {
                    this.apply_format_action(KnowledgeFormatAction::Heading(level), window, cx);
                    cx.stop_propagation();
                }),
            ));
        }
        content
    }

    fn render_list_format_menu(&self, cx: &mut Context<Self>) -> gpui::Div {
        let items = [
            (
                LucideIcon::List,
                self.labels.format_bullet_list.clone(),
                "-",
                KnowledgeFormatAction::BulletList,
            ),
            (
                LucideIcon::ListOrdered,
                self.labels.format_ordered_list.clone(),
                "1.",
                KnowledgeFormatAction::OrderedList,
            ),
            (
                LucideIcon::ListChecks,
                self.labels.format_task_list.clone(),
                "[ ]",
                KnowledgeFormatAction::TaskList,
            ),
        ];
        let mut content = context_menu_event_boundary(
            dropdown_menu_content(&self.tokens).w(px(KNOWLEDGE_FORMAT_LIST_MENU_WIDTH)),
        );
        for (icon, label, hint, action) in items {
            let row = dropdown_menu_item_with_icon(&self.tokens, icon.path(), label, false, false)
                .child(dropdown_menu_shortcut(&self.tokens, hint));
            content = content.child(context_menu_action(
                row,
                false,
                false,
                cx.listener(move |this, _event, window, cx| {
                    this.apply_format_action(action, window, cx);
                    cx.stop_propagation();
                }),
            ));
        }
        content
    }

    fn render_insert_format_menu(&self, cx: &mut Context<Self>) -> gpui::Div {
        let mut content = context_menu_event_boundary(
            dropdown_menu_content(&self.tokens).w(px(KNOWLEDGE_FORMAT_INSERT_MENU_WIDTH)),
        );
        let render_item = |icon: LucideIcon,
                           label: String,
                           hint: Option<&'static str>,
                           action: KnowledgeFormatAction,
                           cx: &mut Context<Self>| {
            let mut row =
                dropdown_menu_item_with_icon(&self.tokens, icon.path(), label, false, false);
            if let Some(hint) = hint {
                row = row.child(dropdown_menu_shortcut(&self.tokens, hint));
            }
            context_menu_action(
                row,
                false,
                false,
                cx.listener(move |this, _event, window, cx| {
                    this.apply_format_action(action, window, cx);
                    cx.stop_propagation();
                }),
            )
        };

        content = content
            .child(render_item(
                LucideIcon::Table,
                self.labels.format_table.clone(),
                None,
                KnowledgeFormatAction::Table,
                cx,
            ))
            .child(render_item(
                LucideIcon::Minus,
                self.labels.format_horizontal_rule.clone(),
                Some("---"),
                KnowledgeFormatAction::HorizontalRule,
                cx,
            ))
            .child(dropdown_menu_separator(&self.tokens))
            .child(render_item(
                LucideIcon::Sigma,
                self.labels.format_inline_math.clone(),
                Some("$"),
                KnowledgeFormatAction::InlineMath,
                cx,
            ))
            .child(render_item(
                LucideIcon::Sigma,
                self.labels.format_display_math.clone(),
                Some("$$"),
                KnowledgeFormatAction::DisplayMath,
                cx,
            ));
        content
    }
    pub(super) fn initialize_preview(
        &mut self,
        preferences: oxideterm_settings::KnowledgeEditorUiState,
        cx: &mut Context<Self>,
    ) {
        if self.is_markdown {
            self.mode = preferences.mode;
            self.source_ratio = if preferences.source_ratio.is_finite() {
                preferences.source_ratio.clamp(0.2, 0.8)
            } else {
                0.5
            };
        }
        self.editor.update(cx, |editor, _| {
            editor.set_read_only(self.mode == KnowledgeEditorMode::Preview)
        });
        self.sync_render_caches(cx);
        self._viewport_subscription = Some(cx.subscribe(
            &self.editor,
            |this, _, event: &EditorViewportChanged, cx| {
                if this.mode != KnowledgeEditorMode::Split
                    || event.origin == EditorScrollOrigin::Synchronization
                {
                    return;
                }
                if event.origin == EditorScrollOrigin::User {
                    this.preview_leads = false;
                }
                if !this.preview_leads {
                    this.sync_from_editor(cx);
                }
            },
        ));
        let weak = cx.entity().downgrade();
        self.preview_scroll
            .scroll_sync
            .set_callback(move |anchor, _, app| {
                let _ = weak.update(app, |this, cx| {
                    if this.mode != KnowledgeEditorMode::Split
                        || anchor.version != this.observed_buffer_version
                    {
                        return;
                    }
                    this.preview_leads = true;
                    this.editor.update(cx, |editor, cx| {
                        editor.scroll_to_source(
                            EditorScrollAnchor {
                                version: anchor.version,
                                source_position: anchor.position,
                                viewport_y: anchor.viewport_y,
                                at_start: anchor.at_start,
                                at_end: anchor.at_end,
                            },
                            cx,
                        )
                    });
                });
            });
        if self.mode != KnowledgeEditorMode::Source && self.is_markdown {
            self.load_preview(cx);
        }
    }

    pub(super) fn emit_preferences(&self, cx: &mut Context<Self>) {
        if self.is_markdown {
            cx.emit(KnowledgeDocumentEditorEvent::PreferencesChanged(
                oxideterm_settings::KnowledgeEditorUiState {
                    mode: self.mode,
                    source_ratio: self.source_ratio,
                },
            ));
        }
    }

    pub(super) fn remap_preview_anchor(&mut self, changes: &[oxideterm_editor_core::BufferChange]) {
        let mut anchor = self
            .pending_preview_anchor
            .or_else(|| self.preview_scroll.scroll_sync.anchor());
        if let Some(anchor) = &mut anchor {
            for change in changes {
                if anchor.version == change.before_version {
                    anchor.position = change.map_position(anchor.position);
                    anchor.version = change.after_version;
                }
            }
        }
        self.pending_preview_anchor = anchor;
        self.preview_leads = false;
    }

    pub(super) fn sync_from_editor(&mut self, cx: &mut Context<Self>) {
        let anchor = self.editor.read(cx).scroll_anchor();
        let anchor = SourceAnchor {
            version: anchor.version,
            position: anchor.source_position,
            viewport_y: anchor.viewport_y,
            at_start: anchor.at_start,
            at_end: anchor.at_end,
        };
        self.pending_preview_anchor = Some(anchor);
        self.preview_scroll.scroll_sync.request(anchor);
        cx.notify();
    }

    pub(super) fn schedule_preview(&mut self, cx: &mut Context<Self>) {
        self.preview_timer = Some(cx.spawn(async move |weak, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(120))
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.preview_timer = None;
                this.load_preview(cx);
            });
        }));
    }

    pub(super) fn load_preview(&mut self, cx: &mut Context<Self>) {
        if self.preview_running || !self.cache_visible || self.mode == KnowledgeEditorMode::Source {
            return;
        }
        if self.preview_document.is_some()
            && self
                .preview_source_draft
                .as_ref()
                .is_some_and(|source| source.same(&self.draft))
        {
            self.preview_version = self.observed_buffer_version;
            self.preview_scroll
                .scroll_sync
                .set_version(self.preview_version);
            return;
        }
        if self.preview_document.is_none() && self.preview_version != self.observed_buffer_version {
            self.preview_scroll.invalidate_document_cache();
        }
        self.preview_running = true;
        let source = self.draft.clone();
        let previous = self
            .preview_source_draft
            .clone()
            .zip(self.preview_document.clone());
        let version = self.observed_buffer_version;
        self.preview_task = Some(cx.spawn(async move |weak, cx| {
            let document = cx
                .background_executor()
                .spawn(async move {
                    let text = source.as_ref();
                    if let Some((before, doc)) = previous
                        && let Some(patch) = paragraph_edit(before.as_ref(), text, &doc)
                    {
                        return Ok(patch);
                    }
                    Err(oxideterm_gpui_markdown::parser::parse_with_source_ranges(
                        text,
                    ))
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.preview_running = false;
                if this.observed_buffer_version == version {
                    match document {
                        Ok(patch) => patch.apply(
                            this.preview_document
                                .as_mut()
                                .expect("preview owner cancelled before release"),
                        ),
                        Err(full) => this.preview_document = Some(full),
                    }
                    this.preview_source_draft = Some(this.draft.clone());
                    this.preview_version = version;
                    this.preview_scroll.scroll_sync.set_version(version);
                    if this.mode == KnowledgeEditorMode::Split && !this.preview_leads {
                        this.sync_from_editor(cx);
                    } else if let Some(anchor) = this.pending_preview_anchor.take() {
                        this.preview_scroll.scroll_sync.request(anchor);
                    }
                    cx.notify();
                } else if this.preview_timer.is_none() && this.mode != KnowledgeEditorMode::Source {
                    this.load_preview(cx);
                }
            });
        }));
    }

    pub(super) fn resize_split(&mut self, x: f32, cx: &mut Context<Self>) {
        if !self.split_dragging {
            return;
        }
        if let Some(bounds) = self.split_bounds {
            self.source_ratio = ((x - f32::from(bounds.origin.x))
                / f32::from(bounds.size.width).max(1.0))
            .clamp(0.2, 0.8);
            cx.notify();
        }
    }

    pub(super) fn finish_split_resize(&mut self, cx: &mut Context<Self>) {
        if self.split_dragging {
            self.split_dragging = false;
            self.emit_preferences(cx);
        }
    }
}
