#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct AiStickyPrompt {
    list_index: usize,
    message_index: usize,
}

fn ai_sticky_prompt_overlay(
    mut list: AnyElement,
    state: gpui::ListState,
    prompts: Rc<[AiStickyPrompt]>,
    message_end: usize,
    mut render: impl FnMut(AiStickyPrompt, &mut Window, &mut App) -> Option<AnyElement> + 'static,
) -> impl IntoElement {
    gpui::canvas(
        move |bounds, window, cx| {
            list.layout_as_root(
                gpui::size(
                    gpui::AvailableSpace::Definite(bounds.size.width),
                    gpui::AvailableSpace::Definite(bounds.size.height),
                ),
                window,
                cx,
            );
            list.prepaint_at(bounds.origin, window, cx);
            // Resolve the sticky header after the list measures this frame's scroll position.
            let sticky = (|| {
                let top = state.logical_scroll_top().item_ix;
                if top >= message_end {
                    return None;
                }
                let next = prompts.partition_point(|prompt| prompt.list_index <= top);
                let prompt = *prompts.get(next.checked_sub(1)?)?;
                if prompt.list_index == top {
                    return None;
                }
                let mut content = render(prompt, window, cx)?;
                let size = content.layout_as_root(
                    gpui::size(
                        gpui::AvailableSpace::Definite(bounds.size.width),
                        gpui::AvailableSpace::MinContent,
                    ),
                    window,
                    cx,
                );
                // The next question pushes the old one out instead of being covered by it.
                let displacement = prompts
                    .get(next)
                    .and_then(|next| state.bounds_for_item(next.list_index))
                    .map_or(px(0.0), |next| {
                        (next.top() - bounds.top() - size.height).min(px(0.0))
                    });
                window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
                    content.prepaint_at(
                        bounds.origin + gpui::point(px(0.0), displacement),
                        window,
                        cx,
                    );
                });
                Some(content)
            })();
            (list, sticky)
        },
        move |bounds, (mut list, sticky), window, cx| {
            // The material samples the already-painted list. Its opaque fallback
            // covers the same region when the render profile disables blur.
            window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
                list.paint(window, cx);
            });
            if let Some(mut content) = sticky {
                window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
                    content.paint(window, cx)
                });
            }
        },
    )
    .absolute()
    .inset_0()
}

impl AiAssistantSidebarView {
    fn render_ai_sticky_prompt(
        &self,
        conversation_id: &str,
        prompt: AiStickyPrompt,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let ai = self.state.read(cx);
        let conversation = ai.active_sidebar_conversation()?;
        if conversation.id != conversation_id {
            return None;
        }
        let message = conversation.messages.get(prompt.message_index)?;
        if message.role != AiChatRole::User {
            return None;
        }
        // GPUI owns this bounded display copy for the current frame only. No
        // prompt body is retained in overlay state, diagnostics or async tasks.
        let mut preview: String = message.content.chars().take(1024).collect();
        if preview.len() < message.content.len() {
            preview.push('…');
        }
        let state = ai.chat_ui().message_list_state.clone();
        let wheel_state = state.clone();
        let label = self.i18n.t("ai.chat.back_to_question");
        let tokens = self.tokens;
        let body = div()
            .w_full()
            .flex()
            .items_center()
            .gap(px(tokens.spacing.two))
            .child(
                div()
                    .flex_none()
                    .w(px(2.0))
                    .h(px(11.0))
                    .rounded_full()
                    .bg(rgba((tokens.ui.accent << 8) | 0x80)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(tokens.metrics.ui_text_xs))
                    .line_height(px(16.0))
                    .text_color(rgb(tokens.ui.text_secondary))
                    .child(preview),
            )
            .child(Self::render_lucide_icon(
                LucideIcon::ArrowUp,
                11.0,
                rgb(tokens.ui.text_muted),
            ));
        let conversation_id = conversation_id.to_owned();
        let button = self
            .agent_control(
                "ai-sticky-question".into(),
                label.clone(),
                body.cursor_pointer(),
                move |this, _, cx| {
                    if this
                        .state
                        .read(cx)
                        .conversation_state()
                        .active_conversation_id
                        .as_deref()
                        == Some(&conversation_id)
                    {
                        state.scroll_to(gpui::ListOffset {
                            item_ix: prompt.list_index,
                            offset_in_item: px(0.0),
                        });
                        cx.notify();
                    }
                },
                cx,
            )
            .tooltip(move |_, cx| {
                oxideterm_gpui_ui::tooltip::tooltip_view(tokens, label.clone(), None, cx)
            });
        // Exempt the sticky header from the sidebar's enclosing tab_surface tint
        // budget so its opaque background is not clamped transparent.
        let divider = if tokens.is_modern_shell() {
            oxideterm_gpui_ui::hairline_divider_color(&tokens, false)
        } else {
            self.workspace_chrome_divider()
        };
        Some(oxideterm_gpui_ui::opaque_control_surface(
            material_surface(&tokens, div(), MaterialRole::StickyHeader)
                .w_full()
                .px(px(tokens.spacing.three))
                .py(px(5.0))
                .border_b_1()
                .border_color(divider)
                .occlude()
                .on_scroll(cx.listener(move |_, event: &gpui::ScrollEvent, _, cx| {
                    wheel_state.scroll_by(
                        -event
                            .delta
                            .pixel_delta_for_viewport(px(20.0), wheel_state.viewport_bounds().size)
                            .y,
                    );
                    cx.notify();
                    cx.stop_propagation();
                }))
                .child(button),
        ))
    }
}
