const AI_DRAFT_IMAGE_TILE_SIZE: f32 = 56.0;
const AI_MESSAGE_IMAGE_TILE_SIZE: f32 = 64.0;
const AI_IMAGE_REMOVE_BUTTON_SIZE: f32 = 18.0;

fn fit_ai_image_preview_dimensions(
    width: u32,
    height: u32,
    window_size: Option<(f32, f32)>,
) -> (f32, f32) {
    let (win_w, win_h) = window_size.unwrap_or((1100.0, 760.0));
    let max_w = (win_w * 0.84).clamp(320.0, 960.0);
    let max_h = (win_h * 0.74).clamp(240.0, 700.0);
    if width == 0 || height == 0 {
        return (max_w.min(560.0), max_h.min(400.0));
    }
    let w = width as f32;
    let h = height as f32;
    // Scale down oversized images proportionally; avoid upscaling small images past 1:1.
    let scale = (max_w / w).min(max_h / h).min(1.0);
    ((w * scale).max(64.0), (h * scale).max(64.0))
}

impl AiAssistantSidebarView {
    fn cached_ai_image_thumbnail(&self, image: &AiImageAttachment, cx: &App) -> Arc<gpui::Image> {
        let mut cache = self.state.read(cx).chat_ui().image_thumbnails.borrow_mut();
        if let Some(image) = cache.get(&image.id) {
            return image.clone();
        }
        if cache.len() >= 64 {
            cache.clear();
        }
        cache
            .entry(image.id.clone())
            .or_insert_with(|| {
                Arc::new(gpui::Image::from_bytes(
                    gpui::ImageFormat::Png,
                    base64::engine::general_purpose::STANDARD
                        .decode(image.thumbnail.as_bytes())
                        .unwrap_or_default(),
                ))
            })
            .clone()
    }

    pub fn render_ai_images(
        &self,
        images: &[AiImageAttachment],
        draft: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let tile_size = if draft {
            AI_DRAFT_IMAGE_TILE_SIZE
        } else {
            AI_MESSAGE_IMAGE_TILE_SIZE
        };
        let mut row = div()
            .w_full()
            .min_w_0()
            .flex()
            .items_center()
            .when(!draft, |row| row.flex_wrap())
            .gap(px(6.0));
        for image in images {
            let thumbnail = self.cached_ai_image_thumbnail(image, cx);
            let image_copy = if draft {
                image.clone()
            } else {
                image.preview_only()
            };
            let title = if image.name.is_empty() {
                self.i18n.t("ai.images.pasted")
            } else {
                image.name.clone()
            };
            let tokens = self.tokens;
            let tooltip_title = title.clone();
            let border_color = if draft {
                rgb(self.tokens.ui.border)
            } else {
                rgba((self.tokens.ui.border << 8) | 0xcc)
            };
            let modern = self.tokens.is_modern_shell();
            let accent_border = rgb(self.tokens.ui.accent);
            let tile_radius = if modern {
                self.tokens.radii.modern_row()
            } else {
                self.tokens.radii.md
            };
            let inner_radius = (tile_radius - 1.0).max(0.0);
            let tile = self
                .agent_control(
                    format!("ai-image-{}-{draft}", image.id),
                    title,
                    div()
                        .size(px(tile_size))
                        .overflow_hidden()
                        .rounded(px(tile_radius))
                        .border_1()
                        .border_color(if modern {
                            oxideterm_gpui_ui::control_border_color(&self.tokens)
                        } else {
                            border_color
                        })
                        .bg(if modern {
                            rgb(self.tokens.ui.bg_secondary)
                        } else {
                            rgb(self.tokens.ui.bg_panel)
                        })
                        .cursor_pointer()
                        .hover(move |style| style.border_color(accent_border))
                        .child(
                            gpui::image_cache(gpui::retain_recent(
                                format!("ai-image-cache-{}", image.id),
                                0,
                            ))
                            .size_full()
                            .child(
                                gpui::img(thumbnail)
                                    .size_full()
                                    .rounded(px(inner_radius))
                                    .object_fit(gpui::ObjectFit::Cover),
                            ),
                        ),
                    move |this, _, cx| this.preview_ai_image(image_copy.clone(), cx),
                    cx,
                )
                .tooltip(move |_, cx| {
                    oxideterm_gpui_ui::tooltip::tooltip_view(
                        tokens,
                        tooltip_title.clone(),
                        None,
                        cx,
                    )
                });
            let mut card = div().relative().flex_none().size(px(tile_size)).child(tile);
            if draft {
                let id = image.id.clone();
                let label = self.i18n.t("ai.images.remove");
                let remove = self
                    .agent_control(
                        format!("remove-ai-image-{id}"),
                        label.clone(),
                        div()
                            .size(px(AI_IMAGE_REMOVE_BUTTON_SIZE))
                            .rounded_full()
                            .bg(rgba(0x00000099))
                            .hover(|style| style.bg(rgba(0x000000cc)))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .child(Self::render_lucide_icon(LucideIcon::X, 10.0, rgb(0xffffff))),
                        move |this, _, cx| {
                            let closed_preview = this.state.update(cx, |ai, _| {
                                ai.chat_images_mut().retain(|image| image.id != id);
                                let was_previewing = ai
                                    .chat_ui()
                                    .image_preview
                                    .as_ref()
                                    .is_some_and(|preview| preview.id == id);
                                if was_previewing {
                                    ai.set_chat_image_preview(None);
                                }
                                was_previewing
                            });
                            if closed_preview {
                                (this.bindings.request)(
                                    AiTranscriptRequest::RefreshOverlay,
                                    None,
                                    cx,
                                );
                            }
                            cx.notify();
                        },
                        cx,
                    )
                    .absolute()
                    .top(px(3.0))
                    .right(px(3.0))
                    .tooltip(move |_, cx| {
                        oxideterm_gpui_ui::tooltip::tooltip_view(tokens, label.clone(), None, cx)
                    });
                card = card.child(remove);
            }
            row = row.child(card);
        }
        row.into_any_element()
    }

    pub fn render_ai_image_preview_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(preview) = self.state.read(cx).chat_ui().image_preview.clone() else {
            return div().into_any_element();
        };
        let window_size = self.state.read(cx).chat_ui().overlay_window_size;
        let (display_w, display_h) =
            fit_ai_image_preview_dimensions(preview.width, preview.height, window_size);
        let card_width = (display_w + 24.0).max(300.0);
        let close_label = self.i18n.t("ai.message.cancel");
        let tokens = self.tokens;

        let header = div()
            .w_full()
            .min_w_0()
            .px(px(14.0))
            .py(px(10.0))
            .border_b_1()
            .border_color(rgb(self.tokens.ui.border))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(self.tokens.metrics.ui_text_sm))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(rgb(self.tokens.ui.text))
                            .child(preview.title),
                    )
                    .when(preview.width > 0 && preview.height > 0, |row| {
                        row.child(
                            div()
                                .flex_none()
                                .text_size(px(self.tokens.metrics.ui_text_xs))
                                .text_color(rgb(self.tokens.ui.text_muted))
                                .child(format!("{} × {}", preview.width, preview.height)),
                        )
                    }),
            )
            .child(
                oxideterm_gpui_ui::button::icon_button(
                    &self.tokens,
                    Self::render_lucide_icon(LucideIcon::X, 14.0, rgb(self.tokens.ui.text_muted)),
                    IconButtonOptions::compact(24.0),
                )
                .id("ai-image-preview-close")
                .tooltip(move |_, cx| {
                    oxideterm_gpui_ui::tooltip::tooltip_view(tokens, close_label.clone(), None, cx)
                })
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.close_popovers(cx);
                        cx.stop_propagation();
                    }),
                ),
            );

        let modal_card = oxideterm_gpui_ui::modal_container(&self.tokens)
            .w(px(card_width))
            .flex()
            .flex_col()
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .on_mouse_down(MouseButton::Right, |_, _, cx| {
                cx.stop_propagation();
            })
            .child(header)
            .child(
                div()
                    .w_full()
                    .p(px(12.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child({
                        let modern = self.tokens.is_modern_shell();
                        let preview_radius = if modern {
                            oxideterm_theme::UiRadii::modern_concentric(
                                self.tokens.radii.modern_modal(),
                                12.0,
                            )
                        } else {
                            self.tokens.radii.md
                        };
                        div()
                            .rounded(px(preview_radius))
                            .bg(if modern {
                                rgb(self.tokens.ui.bg_secondary)
                            } else {
                                rgb(self.tokens.ui.bg_panel)
                            })
                            .overflow_hidden()
                            .child(
                                gpui::img(preview.image)
                                    .w(px(display_w))
                                    .h(px(display_h))
                                    .rounded(px(preview_radius))
                                    .object_fit(gpui::ObjectFit::Contain),
                            )
                    }),
            );

        gpui::deferred(oxideterm_gpui_ui::modal::staged_dialog_overlay(
            &self.tokens,
            "ai-image-preview-dialog",
            oxideterm_gpui_ui::modal::TauriBackdropRole::Dialog,
            oxideterm_gpui_ui::modal::staged_overlay_root()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.close_popovers(cx);
                        cx.stop_propagation();
                    }),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|this, _, _, cx| {
                        this.close_popovers(cx);
                        cx.stop_propagation();
                    }),
                ),
            modal_card,
            8.0,
            oxideterm_gpui_ui::motion::MotionDuration::Control,
            true,
        ))
        .with_priority(oxideterm_gpui_ui::modal::TAURI_POPOVER_LAYER_PRIORITY)
        .into_any_element()
    }

    fn preview_ai_image(&self, image: AiImageAttachment, cx: &mut App) {
        let request = self.bindings.request.clone();
        let title = if image.name.is_empty() {
            self.i18n.t("ai.images.pasted")
        } else {
            image.name.clone()
        };
        let thumbnail = self.cached_ai_image_thumbnail(&image, cx);
        let width = image.width;
        let height = image.height;
        self.state.update(cx, |state, cx| {
            if state
                .chat_ui()
                .image_preview
                .as_ref()
                .is_some_and(|preview| preview.id == image.id)
            {
                state.set_chat_image_preview(None);
                cx.notify();
                return;
            }
            let conversation = state.conversation_state().active_conversation_id.clone();
            let id = image.id.clone();
            let format = match image.mime_type.as_str() {
                "image/jpeg" => gpui::ImageFormat::Jpeg,
                "image/webp" => gpui::ImageFormat::Webp,
                _ => gpui::ImageFormat::Png,
            };
            // Open the lightbox immediately with the cached thumbnail, then upgrade
            // in place once the full-resolution bytes finish loading.
            state.set_chat_image_preview(Some(crate::state::AiImagePreview {
                id: id.clone(),
                title: title.clone(),
                width,
                height,
                image: thumbnail,
            }));
            cx.notify();

            let work = (self.bindings.image_bytes)(state, conversation.clone(), image);
            let async_request = request.clone();
            let task = cx.spawn(async move |weak, cx| {
                let result = work.await;
                let _ = weak.update(cx, |state, cx| {
                    if state.conversation_state().active_conversation_id != conversation {
                        return;
                    }
                    if !state
                        .chat_ui()
                        .image_preview
                        .as_ref()
                        .is_some_and(|preview| preview.id == id)
                    {
                        return;
                    }
                    if let Some(bytes) = result {
                        state.set_chat_image_preview(Some(crate::state::AiImagePreview {
                            id,
                            title,
                            width,
                            height,
                            image: Arc::new(gpui::Image::from_bytes(format, bytes)),
                        }));
                        cx.defer(move |cx| {
                            async_request(AiTranscriptRequest::RefreshOverlay, None, cx);
                        });
                        cx.notify();
                    } else {
                        state.set_chat_image_preview(None);
                        cx.defer(move |cx| {
                            async_request(AiTranscriptRequest::RefreshOverlay, None, cx);
                            async_request(AiTranscriptRequest::ImagePreviewFailed, None, cx);
                        });
                        cx.notify();
                    }
                });
            });
            state.set_chat_image_preview_task(task);
        });
        request(AiTranscriptRequest::RefreshOverlay, None, cx);
    }
}
