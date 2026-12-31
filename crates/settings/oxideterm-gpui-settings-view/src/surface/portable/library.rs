use super::*;

pub(super) fn render(
    c: &SettingsControls<'_>,
    _section: SettingsSectionId,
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
    c.settings_card(
        "settings_view.knowledge.semantic_search",
        "settings_view.knowledge.semantic_search_description",
        rows,
    )
}
