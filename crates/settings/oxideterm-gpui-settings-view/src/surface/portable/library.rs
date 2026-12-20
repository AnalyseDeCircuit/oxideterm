use super::*;

pub(super) fn render(
    c: &SettingsControls<'_>,
    section: SettingsSectionId,
    owner: &Entity<PageState>,
    cx: &App,
) -> AnyElement {
    let state = owner.read(cx);
    let text = |key: &str| {
        div()
            .text_size(px(c.tokens.metrics.ui_text_xs))
            .text_color(rgb(c.tokens.ui.text_muted))
            .child(c.i18n.t(key))
            .into_any_element()
    };
    if section == SettingsSectionId::KnowledgeError {
        return c.settings_callout(
            crate::components::SettingsCalloutTone::Error,
            None,
            text("settings_view.knowledge.navigator_load_failed"),
        );
    }
    if section == SettingsSectionId::KnowledgeEmbeddingConfig {
        let mut rows = vec![];
        if matches!(
            &state.knowledge,
            PortableKnowledgeLibrary::Ready {
                keyword_ready: true,
                ..
            }
        ) {
            rows.push(text("settings_view.knowledge.keyword_search_ready"));
        }
        rows.push(text("settings_view.knowledge.keyword_only"));
        return c.settings_card(
            "settings_view.knowledge.semantic_search",
            "settings_view.knowledge.semantic_search_description",
            rows,
        );
    }
    let PortableKnowledgeLibrary::Ready { collections, .. } = &state.knowledge else {
        let status = match state.knowledge {
            PortableKnowledgeLibrary::Loading => "settings_view.known_hosts.loading",
            PortableKnowledgeLibrary::Failed => "settings_view.knowledge.navigator_load_failed",
            _ => "settings_view.knowledge.library_unavailable",
        };
        return c.collection_list(vec![text(status)], true, cx);
    };
    if section == SettingsSectionId::KnowledgeCollections {
        let rows = collections
            .iter()
            .map(|(id, name)| {
                let selected = state.selected_collection.as_ref() == Some(id);
                let id = id.clone();
                let owner = owner.downgrade();
                c.collection_row(
                    name.clone(),
                    None,
                    selected,
                    |row| {
                        if state.documents.is_none() {
                            return row;
                        }
                        row.cursor_pointer()
                            .hover(|style| style.bg(rgb(c.tokens.ui.bg_hover)))
                            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                                let _ = owner.update(cx, |s, cx| {
                                    s.selected_collection = Some(id.clone());
                                    s.document_page = 0;
                                    cx.notify();
                                });
                                cx.stop_propagation();
                            })
                    },
                    None,
                )
            })
            .collect();
        return c.collection_list(rows, !collections.is_empty(), cx);
    }

    let (Some(id), Some(source)) = (&state.selected_collection, &state.documents) else {
        return div().into_any_element();
    };
    const PAGE_SIZE: usize = 100;
    let mut index = state.document_page;
    let load = |page: usize| source(id, page * PAGE_SIZE, PAGE_SIZE);
    let result = load(index).and_then(|page| {
        let last = page.total.saturating_sub(1) / PAGE_SIZE;
        if index > last {
            index = last;
            load(last)
        } else {
            Ok(page)
        }
    });
    let mut rows = Vec::new();
    match result {
        Err(()) => rows.push(text("settings_view.knowledge.navigator_load_failed")),
        Ok(page) => {
            if page.documents.is_empty() {
                rows.push(c.knowledge_empty_row(
                    "lucide/file-text.svg",
                    c.i18n.t("settings_view.knowledge.no_documents"),
                    cx,
                ));
            }
            for document in page.documents {
                rows.push(
                    c.document_row(
                        &document.format,
                        document.title,
                        format!(
                            "{} · {}{}",
                            document.format,
                            document.chunk_count,
                            c.i18n.t("settings_view.knowledge.chunks")
                        ),
                        false,
                        oxideterm_gpui_ui::EntityListRowOptions::new()
                            .has_background_image(c.has_background),
                        vec![],
                    )
                    .id(format!("knowledge-document-row-{}", document.id))
                    .into_any_element(),
                );
            }
            let pages = page.total.div_ceil(PAGE_SIZE);
            if pages > 1 {
                let owner = owner.downgrade();
                rows.push(c.knowledge_pagination(
                    index,
                    pages,
                    page.total,
                    move |target, _, _, cx| {
                        let _ = owner.update(cx, |s, cx| {
                            s.document_page = target;
                            cx.notify();
                        });
                        cx.stop_propagation();
                    },
                ));
            }
        }
    }
    c.settings_card("settings_view.knowledge.navigator_documents", "", rows)
}
