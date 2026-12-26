impl AiAssistantSidebarView {
    fn agent_usage_label(&self, usage: oxideterm_ai::agent::AgentUsage) -> String {
        match (usage.input_tokens, usage.output_tokens) {
            (Some(input), Some(output)) => self
                .i18n
                .t("ai.agents.usage")
                .replace("{{input}}", &input.to_string())
                .replace("{{output}}", &output.to_string()),
            _ => self.i18n.t("ai.agents.usage_unknown"),
        }
    }
    fn agent_control(
        &self,
        id: String,
        label: String,
        body: Div,
        action: impl Fn(&mut AiAssistantSidebarView, &mut Window, &mut Context<AiAssistantSidebarView>)
        + 'static,
        cx: &Context<Self>,
    ) -> gpui::Stateful<Div> {
        let action = std::rc::Rc::new(action);
        let click = action.clone();
        body.id(gpui::SharedString::from(id))
            .role(gpui::Role::Button)
            .aria_label(label)
            .focusable()
            .tab_stop(true)
            .focus_visible(|style| style.border_1().border_color(rgb(self.tokens.ui.accent)))
            .on_click(cx.listener(move |this, _event, window, cx| {
                click(this, window, cx);
                cx.stop_propagation();
            }))
            .on_key_down(
                cx.listener(move |this, event: &gpui::KeyDownEvent, window, cx| {
                    if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                        action(this, window, cx);
                        cx.stop_propagation();
                    }
                }),
            )
    }

    fn agent_button(
        &self,
        id: String,
        label: String,
        action: impl Fn(&mut AiAssistantSidebarView, &mut Window, &mut Context<AiAssistantSidebarView>)
        + 'static,
        cx: &Context<Self>,
    ) -> AnyElement {
        let body = oxideterm_gpui_ui::button::button_with(
            &self.tokens,
            label.clone(),
            oxideterm_gpui_ui::button::ButtonOptions {
                variant: oxideterm_gpui_ui::button::ButtonVariant::Ghost,
                size: oxideterm_gpui_ui::button::ButtonSize::Sm,
                ..Default::default()
            },
        );
        self.agent_control(id, label, body, action, cx)
            .into_any_element()
    }

    fn agent_state_label(&self, state: AgentState) -> String {
        self.i18n.t(match state {
            AgentState::Queued => "ai.agents.queued",
            AgentState::Running => "ai.agents.running",
            AgentState::AwaitingApproval => "ai.agents.approval",
            AgentState::AwaitingParent => "ai.agents.reply",
            AgentState::AwaitingResource => "ai.agents.resource",
            AgentState::AwaitingCondition => "settings_view.ai.waiting_condition",
            AgentState::AwaitingUser => "settings_view.ai.waiting_user",
            AgentState::AwaitingConnection => "settings_view.ai.waiting_connection",
            AgentState::Replanning => "settings_view.ai.replanning",
            AgentState::Stopping => "ai.agents.stopping",
            AgentState::Completed => "ai.agents.completed",
            AgentState::Failed => "ai.agents.failed",
            AgentState::Cancelled => "ai.agents.cancelled",
            AgentState::Interrupted => "ai.agents.interrupted",
        })
    }

    fn configured_agent_models(&self) -> Vec<AgentModel> {
        self.frame().agent_models.clone()
    }

    fn select_agent_model(
        &mut self,
        target: oxideterm_ai::agent::AgentRunId,
        model: AgentModel,
        cx: &mut Context<Self>,
    ) {
        let changed = self.state.update(cx, |ai, _cx| {
            let changed = ai.agents.records.get(&target).is_some_and(|record| {
                ai.agents
                    .host
                    .change_queued_model(&record.snapshot.run, model)
                    .is_ok()
            });
            ai.agents.model_picker_open = false;
            changed
        });
        if !changed {
            (self.bindings.request)(AiTranscriptRequest::AgentModelLocked, None, cx);
        }
        cx.notify();
    }

    fn render_agent_model_picker(
        &self,
        target: oxideterm_ai::agent::AgentRunId,
        cx: &Context<Self>,
    ) -> AnyElement {
        let mut list = div()
            .id("agent-model-options")
            .max_h(px(180.0))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(self.tokens.spacing.one));
        // Imported model lists can repeat entries, even within a single provider.
        for (index, model) in self.configured_agent_models().into_iter().enumerate() {
            let target = target.clone();
            list = list.child(self.agent_button(
                format!("agent-model-{index}-{}-{}", model.provider_id, model.model),
                format!("{} / {}", model.provider_id, model.model),
                move |this, _, cx| this.select_agent_model(target.clone(), model.clone(), cx),
                cx,
            ));
        }
        list.into_any_element()
    }

    fn render_ai_agent_group(&self, message_id: &str, cx: &Context<Self>) -> Option<AnyElement> {
        let agents = &self.state.read(cx).agents;
        let ids = agents.by_parent.get(message_id)?;
        let records = ids.iter().filter_map(|run| agents.records.get(run));
        let revision = agents
            .parent_revisions
            .get(message_id)
            .copied()
            .unwrap_or_default();
        let rows = {
            let mut cache = self.markdown.borrow_mut();
            let frame = cache.frame;
            let entry = cache
                .groups
                .entry(message_id.to_owned())
                .or_insert_with(|| (frame, revision, Rc::default()));
            if entry.1 != revision || entry.2.is_empty() {
                let mut latest = std::collections::BTreeMap::new();
                for record in records.clone() {
                    let slot = latest
                        .entry(&record.snapshot.run.agent_id)
                        .or_insert(record);
                    if slot.created_at_ms < record.created_at_ms {
                        *slot = record;
                    }
                }
                let mut latest: Vec<_> = latest.into_values().collect();
                latest.sort_by_key(|r| r.created_at_ms);
                entry.2 = latest
                    .into_iter()
                    .map(|r| {
                        (
                            r.snapshot.run.run_id.clone(),
                            r.target_labels
                                .iter()
                                .map(AgentText::as_str)
                                .collect::<Vec<_>>()
                                .join(", "),
                        )
                    })
                    .collect();
                entry.1 = revision;
            }
            entry.0 = frame;
            entry.2.clone()
        };
        let group_id = agents
            .records
            .get(&rows.first()?.0)?
            .snapshot
            .run
            .group_id
            .clone();
        let snapshots = rows
            .iter()
            .filter_map(|(id, _)| agents.records.get(id).map(|r| &r.snapshot));
        let active = snapshots.clone().any(|s| !s.state.is_terminal());
        let done = snapshots
            .clone()
            .filter(|s| s.state == AgentState::Completed)
            .count();
        let running = snapshots.filter(|s| s.state == AgentState::Running).count();
        let expanded = self
            .state
            .read(cx)
            .agents
            .expanded_groups
            .get(&group_id)
            .copied()
            .unwrap_or(false);
        let count = self
            .i18n
            .t("ai.agents.heading")
            .replace("{{done}}", &done.to_string())
            .replace("{{total}}", &rows.len().to_string())
            .replace("{{running}}", &running.to_string());
        let toggle_group = group_id.clone();
        let parent_message_id = message_id.to_owned();
        let mut header = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(self.tokens.spacing.one))
            .child(self.agent_control(
                format!("agent-group-{group_id}"),
                count.clone(),
                oxideterm_gpui_ui::ai::ai_tool_condensed_toggle(
                    &self.tokens,
                    count,
                    Self::render_lucide_icon(
                        if expanded {
                            LucideIcon::ChevronDown
                        } else {
                            LucideIcon::ChevronRight
                        },
                        12.0,
                        rgb(self.tokens.ui.text_muted),
                    ),
                    expanded,
                ),
                move |this, _, cx| {
                    this.state.update(cx, |ai, _cx| {
                        ai.agents
                            .expanded_groups
                            .insert(toggle_group.clone(), !expanded);
                        ai.chat_ui()
                            .message_signature_cache
                            .borrow_mut()
                            .dirty
                            .insert(parent_message_id.clone());
                        *ai.agents
                            .parent_revisions
                            .entry(parent_message_id.clone())
                            .or_default() += 1;
                    });
                    cx.notify();
                },
                cx,
            ));
        if active {
            header = header.child(self.agent_button(
                format!("agent-stop-group-{group_id}"),
                self.i18n.t("ai.agents.stop_all"),
                move |this, _, cx| {
                    let ai = this.state.read(cx);
                    if let Some(group) = ai.agents.groups.get(&group_id) {
                        let _ = ai.agents.host.cancel_group(&group.parent);
                    }
                    cx.notify();
                },
                cx,
            ));
        }
        let mut block = ai_tool_block(&self.tokens).child(header);
        if expanded {
            let parent_usage = records
                .clone()
                .max_by_key(|record| record.revision)
                .map(|record| record.parent_usage)
                .unwrap_or_default();
            let child_usage =
                oxideterm_ai::agent::AgentUsage::total(records.map(|record| record.snapshot.usage));
            let total_usage = oxideterm_ai::agent::AgentUsage::total([parent_usage, child_usage]);
            block = block.child(
                div()
                    .text_size(px(11.0))
                    .text_color(rgb(self.tokens.ui.text_muted))
                    .child(
                        self.i18n
                            .t("ai.agents.group_usage")
                            .replace("{{parent}}", &self.agent_usage_label(parent_usage))
                            .replace("{{children}}", &self.agent_usage_label(child_usage))
                            .replace("{{total}}", &self.agent_usage_label(total_usage)),
                    ),
            );
        }
        if expanded {
            for (run, labels) in rows.iter() {
                let Some(snapshot) = agents.records.get(run).map(|r| &r.snapshot) else {
                    continue;
                };
                let labels = labels.clone();
                let id = snapshot.run.run_id.clone();
                let status = self.agent_state_label(snapshot.state);
                let summary = snapshot
                    .result
                    .as_ref()
                    .map(|result| result.summary.as_str())
                    .filter(|summary| !summary.is_empty())
                    .unwrap_or(snapshot.progress.as_str());
                let body = div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(self.tokens.spacing.one))
                    .p(px(self.tokens.spacing.two))
                    .border_b_1()
                    .border_color(rgb(self.tokens.ui.border))
                    .hover(|style| style.bg(rgb(self.tokens.ui.bg_hover)))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(self.tokens.spacing.two))
                            .items_center()
                            .child(Self::render_lucide_icon(
                                match snapshot.state {
                                    AgentState::Completed => LucideIcon::Check,
                                    AgentState::Failed => LucideIcon::AlertTriangle,
                                    AgentState::Running => LucideIcon::LoaderCircle,
                                    _ => LucideIcon::Clock,
                                },
                                12.0,
                                rgb(self.tokens.ui.text_muted),
                            ))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .child(snapshot.title.as_str().to_owned()),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .text_size(px(self.tokens.metrics.ui_text_xs))
                                    .text_color(rgb(self.tokens.ui.text_muted))
                                    .child(status),
                            )
                            .child(Self::render_lucide_icon(
                                LucideIcon::ChevronRight,
                                12.0,
                                rgb(self.tokens.ui.text_muted),
                            )),
                    )
                    .child(
                        div()
                            .text_color(rgb(self.tokens.ui.text_muted))
                            .text_size(px(11.0))
                            .child(labels),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(11.0))
                            .child(summary.to_owned()),
                    )
                    .children(
                        snapshot
                            .resources
                            .iter()
                            .filter(|resource| {
                                resource.kind != oxideterm_ai::agent::OwnedResourceKind::Observation
                                    || resource.state
                                        == oxideterm_ai::agent::OwnedResourceState::Running
                            })
                            .map(|resource| {
                                use oxideterm_ai::agent::{OwnedResourceKind, OwnedResourceState};
                                let key = match resource.state {
                                    OwnedResourceState::Running
                                        if resource.kind == OwnedResourceKind::TerminalCommand =>
                                    {
                                        "settings_view.ai.remote_running"
                                    }
                                    OwnedResourceState::Running => {
                                        "settings_view.ai.waiting_condition"
                                    }
                                    OwnedResourceState::Completed => {
                                        "settings_view.ai.resource_completed"
                                    }
                                    OwnedResourceState::Stopped => {
                                        "settings_view.ai.resource_stopped"
                                    }
                                    OwnedResourceState::OutcomeUnknown => {
                                        "settings_view.ai.resource_unknown"
                                    }
                                };
                                div()
                                    .text_size(px(11.0))
                                    .text_color(rgb(self.tokens.ui.text_muted))
                                    .child(format!(
                                        "{} · {}",
                                        resource.label.as_str(),
                                        self.i18n.t(key)
                                    ))
                            }),
                    );
                let task_row = self
                    .agent_control(
                        format!("agent-task-{id}"),
                        snapshot.title.as_str().to_owned(),
                        body,
                        move |this, _, cx| {
                            this.state
                                .update(cx, |ai, cx| ai.open_agent_detail(id.clone(), cx));
                            cx.notify();
                        },
                        cx,
                    )
                    .flex_1()
                    .min_w_0();
                let mut row = div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .child(task_row);
                if !snapshot.state.is_terminal() {
                    let stop_run = snapshot.run.clone();
                    row = row.child(self.agent_button(
                        format!("agent-row-stop-{}", stop_run.run_id),
                        self.i18n.t("ai.agents.stop"),
                        move |this, _, cx| {
                            let _ = this.state.read(cx).agents.host.stop_child(&stop_run);
                            cx.notify();
                        },
                        cx,
                    ));
                }
                block = block.child(row);
            }
        }
        Some(block.into_any_element())
    }

    fn render_agent_markdown(&self, id: String, text: &str, cx: &Context<Self>) -> AnyElement {
        self.render_ai_markdown_content(&id, &id, text, false, None, cx)
    }

    fn render_ai_agent_detail(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let id = self.state.read(cx).agents.detail.clone()?;
        let record = self
            .state
            .read(cx)
            .agents
            .records
            .get(&id)?
            .metadata_projection();
        let run = record.snapshot.run.clone();
        let state = record.snapshot.state;
        let mut header = div()
            .w_full()
            .min_w_0()
            .flex_none()
            .flex()
            .flex_wrap()
            .gap(px(self.tokens.spacing.one))
            .child(self.agent_button(
                "agent-back".into(),
                self.i18n.t("ai.agents.back"),
                |this, _, cx| {
                    this.state.update(cx, |ai, _cx| {
                        ai.close_agent_detail();
                        ai.agents.model_picker_open = false;
                    });
                    cx.notify();
                },
                cx,
            ));
        header = header.items_center().child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .truncate()
                        .text_size(px(self.tokens.metrics.ui_text_sm))
                        .child(record.snapshot.title.as_str().to_owned()),
                )
                .child(
                    div()
                        .text_size(px(self.tokens.metrics.ui_text_xs))
                        .text_color(rgb(self.tokens.ui.text_muted))
                        .child(self.agent_state_label(state)),
                ),
        );
        if !state.is_terminal() {
            let stop_run = run.clone();
            header = header.child(self.agent_button(
                "agent-stop-one".into(),
                self.i18n.t("ai.agents.stop"),
                move |this, _, cx| {
                    let _ = this.state.read(cx).agents.host.stop_child(&stop_run);
                    cx.notify();
                },
                cx,
            ));
        }
        let mut body = div()
            .id("agent-detail-body")
            .w_full()
            .min_w_0()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(self.tokens.spacing.two))
            .p(px(self.tokens.spacing.three));
        if let Some(scroll) = self.state.read(cx).agents.detail_scroll.get(&id) {
            body = body.track_scroll(scroll);
        }
        if state == AgentState::Queued {
            body = body.child(self.agent_button(
                "agent-queued-model".into(),
                self.i18n.t("ai.agents.change_model"),
                |this, _, cx| {
                    this.state.update(cx, |ai, _cx| {
                        ai.agents.model_picker_open = !ai.agents.model_picker_open
                    });
                    cx.notify();
                },
                cx,
            ));
            if self.state.read(cx).agents.model_picker_open {
                body = body.child(self.render_agent_model_picker(id.clone(), cx));
            }
        }
        if self.state.read(cx).agents.details_loading.contains(&id) {
            body = body.child(ai_tool_heading(
                &self.tokens,
                self.i18n.t("ai.agents.loading"),
            ));
        } else if self.state.read(cx).agents.detail_errors.contains(&id) {
            body = body.child(
                div()
                    .text_color(rgb(self.tokens.ui.error))
                    .child(self.i18n.t("ai.agents.load_error")),
            );
        }
        let owner = crate::state::history::HistoryViewOwner::Agent(
            record.snapshot.conversation_id.clone(),
            id.clone(),
        );
        let (descriptions, live, older, newer) = {
            let ai = self.state.read(cx);
            let page = ai.history_view(&owner);
            let live: Vec<_> = ai
                .agents
                .records
                .get(&id)?
                .messages
                .iter()
                .filter(|message| {
                    message.is_streaming
                        || page.is_none_or(|p| !p.descriptions.contains_key(&message.id))
                        || ai.history_message_is_pending(
                            &record.snapshot.conversation_id,
                            &message.id,
                        )
                })
                .collect();
            let ids: HashSet<_> = live.iter().map(|m| m.id.as_str()).collect();
            let descriptions: Vec<_> = page
                .into_iter()
                .flat_map(|p| p.ordered.iter())
                .filter(|id| !ids.contains(id.as_str()))
                .cloned()
                .collect();
            (
                descriptions,
                live,
                page.is_some_and(|page| page.before.is_some()),
                page.is_some_and(|page| page.after.is_some()),
            )
        };
        for (enabled, older, label) in [
            (older, true, "ai.history.older"),
            (newer, false, "ai.history.newer"),
        ] {
            if enabled {
                let id = id.clone();
                body = body.child(self.agent_button(
                    format!("agent-page-{older}"),
                    self.i18n.t(label),
                    move |this, _, cx| {
                        this.state.update(cx, |ai, cx| {
                            ai.load_agent_message_page(id.clone(), Some(older), cx)
                        });
                        cx.notify();
                    },
                    cx,
                ));
            }
        }
        if !descriptions.is_empty() {
            if let Some(list) = self.state.read(cx).agents.detail_lists.get(&id).cloned() {
                if list.item_count() != descriptions.len() {
                    list.reset(descriptions.len());
                }
                let entity = cx.entity();
                let owner = owner.clone();
                body = body.child(
                    tauri_virtual_list(list, ai_chat_virtual_list_spec(), move |index, _, cx| {
                        let Some(description) = descriptions.get(index) else {
                            return div().into_any_element();
                        };
                        entity.update(cx, |this, cx| {
                            let Some(description) = this
                                .state
                                .read(cx)
                                .history_view(&owner)
                                .and_then(|p| p.descriptions.get(description))
                                .cloned()
                            else {
                                return div().into_any_element();
                            };
                            this.render_ai_history_description(owner.clone(), &description, cx)
                        })
                    })
                    .w_full()
                    .h(px(400.0)),
                );
            }
        }
        for view in live {
            body = body.child(self.render_ai_history_message(view, false, None, true, cx));
        }
        let auxiliary_key = format!("agent-{id}-context");
        let auxiliary_open = self
            .state
            .read(cx)
            .chat_ui()
            .tool_call_expansion_state
            .contains(&auxiliary_key);
        body = body.child(self.agent_control(
            auxiliary_key.clone(),
            self.i18n.t("ai.agents.context"),
            oxideterm_gpui_ui::ai::ai_tool_condensed_toggle(
                &self.tokens,
                self.i18n.t("ai.agents.context"),
                Self::render_lucide_icon(
                    if auxiliary_open {
                        LucideIcon::ChevronDown
                    } else {
                        LucideIcon::ChevronRight
                    },
                    12.0,
                    rgb(self.tokens.ui.text_muted),
                ),
                auxiliary_open,
            ),
            move |this, _, cx| {
                this.state.update(cx, |ai, _| {
                    ai.toggle_tool_call_expansion(auxiliary_key.clone());
                });
                cx.notify();
            },
            cx,
        ));
        if auxiliary_open {
            body = body
                .child(ai_tool_heading(
                    &self.tokens,
                    format!(
                        "{}: {} / {}",
                        self.i18n.t("ai.agents.model"),
                        record.snapshot.model.provider_id,
                        record.snapshot.model.model
                    ),
                ))
                .child(ai_tool_heading(
                    &self.tokens,
                    record
                        .target_labels
                        .iter()
                        .map(AgentText::as_str)
                        .collect::<Vec<_>>()
                        .join(", "),
                ));
            body = body.child(self.render_agent_markdown(
                format!("agent-{id}-task"),
                record.snapshot.task.as_str(),
                cx,
            ));
            let mut runs: Vec<_> = self
                .state
                .read(cx)
                .agents
                .records
                .values()
                .filter(|other| {
                    other.snapshot.run.agent_id == run.agent_id
                        && other.snapshot.run.group_id == run.group_id
                })
                .map(|other| {
                    (
                        other.created_at_ms,
                        other.snapshot.run.run_id.clone(),
                        other.snapshot.state,
                    )
                })
                .collect();
            runs.sort_by_key(|(created, _, _)| *created);
            if runs.len() > 1 {
                body = body.child(ai_tool_heading(&self.tokens, self.i18n.t("ai.agents.runs")));
                for (index, (_, other, state)) in runs.into_iter().enumerate() {
                    let label = format!("#{} · {}", index + 1, self.agent_state_label(state));
                    body = body.child(self.agent_button(
                        format!("agent-run-{other}"),
                        label,
                        move |this, _, cx| {
                            this.state
                                .update(cx, |ai, cx| ai.open_agent_detail(other.clone(), cx));
                            cx.notify();
                        },
                        cx,
                    ));
                }
            }
            let communication =
                self.state
                    .read(cx)
                    .agents
                    .communication_pages
                    .get(&id)
                    .map(|view| {
                        (
                            view.page.clone(),
                            view.cursors.len() > 1,
                            view.loading,
                            view.failed,
                        )
                    });
            if let Some((page, newer, loading, failed)) = communication {
                body = body.child(ai_tool_heading(
                    &self.tokens,
                    self.i18n.t("ai.agents.communication"),
                ));
                for (enabled, direction, label) in [
                    (
                        page.as_ref().is_some_and(|page| page.before.is_some()),
                        Some(true),
                        "ai.history.older",
                    ),
                    (newer, Some(false), "ai.history.newer"),
                    (failed, None, "common.actions.retry"),
                ] {
                    if enabled && !loading {
                        let id = id.clone();
                        body = body.child(self.agent_button(
                            format!("agent-communication-{label}"),
                            self.i18n.t(label),
                            move |this, _, cx| {
                                this.state.update(cx, |ai, cx| {
                                    ai.load_agent_communication(id.clone(), direction, cx)
                                });
                                cx.notify();
                            },
                            cx,
                        ));
                    }
                }
                if loading {
                    body = body.child(self.i18n.t("ai.history.loading"));
                }
                if failed {
                    body = body.child(self.i18n.t("ai.agents.load_error"));
                }
                if let Some(page) = page {
                    let message = &page.message;
                    let label = self.i18n.t(if message.consumed {
                        "ai.agents.consumed"
                    } else {
                        "ai.agents.received"
                    });
                    body = body.child(div().text_size(px(11.0)).child(format!(
                        "{} → {} · {label}",
                        if message.from.agent_id == run.agent_id {
                            record.snapshot.title.as_str().to_owned()
                        } else {
                            self.i18n.t("ai.agents.parent")
                        },
                        if message.to.agent_id == run.agent_id {
                            record.snapshot.title.as_str().to_owned()
                        } else {
                            self.i18n.t("ai.agents.parent")
                        }
                    )));
                    let message = AiChatMessage {
                        id: format!("agent-communication-{}", page.sequence),
                        role: AiChatRole::Assistant,
                        content: message.text.as_str().into(),
                        timestamp_ms: 0,
                        model: None,
                        context: None,
                        thinking_content: None,
                        is_streaming: false,
                        metadata: None,
                        tool_call_id: None,
                        tool_calls: Vec::new(),
                        turn: None,
                        transcript_ref: None,
                        summary_ref: None,
                        branches: None,
                        suggestions: Vec::new(),
                    };
                    body = body.child(self.render_ai_owned_message(
                        owner,
                        Arc::new(oxideterm_ai::HistoryMessageView {
                            first_section: 0,
                            message,
                            section: 0,
                            sections: 1,
                            more: page.more.clone(),
                        }),
                        false,
                        None,
                        cx,
                    ));
                }
            }
            body = body.child(self.agent_usage_label(record.snapshot.usage));
        }
        Some(
            div()
                .size_full()
                .flex()
                .flex_col()
                .min_h_0()
                .child(header)
                .child(body)
                .into_any_element(),
        )
    }
}
