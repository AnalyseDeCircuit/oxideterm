use super::*;
use oxideterm_gpui_editor::line_edit::{FieldEvent, LineField};
use oxideterm_gpui_shell::tabs::rename;

#[derive(Clone, Copy)]
pub(super) enum Field {
    Sessions,
    TabTitle,
    Marketplace,
    PageSize,
    PageJump,
}

impl Field {
    fn placeholder(self) -> &'static str {
        match self {
            Self::Sessions => "sidebar.search.placeholder",
            Self::TabTitle => "tabbar.rename_tab_placeholder",
            Self::Marketplace => "plugin.search_placeholder",
            Self::PageSize => "plugin.per_page",
            Self::PageJump => "plugin.jump_to_page",
        }
    }
}

pub(super) struct Fields {
    sessions: Entity<LineField>,
    title: Entity<LineField>,
    marketplace: Entity<LineField>,
    page_size: Entity<LineField>,
    page_jump: Entity<LineField>,
    pub(super) renaming: Option<TabId>,
}

impl Fields {
    pub(super) fn new(
        tokens: ThemeTokens,
        i: &I18n,
        w: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Self {
        let mut mount = |field: Field| {
            let view = cx.new(|cx| {
                let input = LineField::new(
                    tokens,
                    i.t(field.placeholder()),
                    matches!(field, Field::Marketplace | Field::Sessions),
                    cx,
                );
                if matches!(field, Field::TabTitle) {
                    input.fill_height()
                } else {
                    input
                }
            });
            cx.subscribe_in(&view, w, move |h, _, e, w, cx| {
                h.field_event(field, *e, w, cx)
            })
            .detach();
            view
        };
        Self {
            sessions: mount(Field::Sessions),
            title: mount(Field::TabTitle),
            marketplace: mount(Field::Marketplace),
            page_size: mount(Field::PageSize),
            page_jump: mount(Field::PageJump),
            renaming: None,
        }
    }
    pub(super) fn view(&self, field: Field) -> &Entity<LineField> {
        match field {
            Field::Sessions => &self.sessions,
            Field::TabTitle => &self.title,
            Field::Marketplace => &self.marketplace,
            Field::PageSize => &self.page_size,
            Field::PageJump => &self.page_jump,
        }
    }
    pub(super) fn environment(&self, t: ThemeTokens, i: &I18n, cx: &mut App) {
        for field in [Field::Sessions, Field::TabTitle, Field::Marketplace] {
            self.view(field)
                .update(cx, |v, cx| v.environment(t, i.t(field.placeholder()), cx));
        }
    }
    pub(super) fn owns_keys(&self, w: &Window, cx: &App) -> bool {
        [
            &self.sessions,
            &self.marketplace,
            &self.page_size,
            &self.page_jump,
        ]
        .into_iter()
        .any(|v| v.read(cx).focus_handle(cx).is_focused(w))
    }
}

impl Workspace {
    pub(crate) fn plugin_page_field(&self, jump: bool) -> &Entity<LineField> {
        self.fields.view(if jump {
            Field::PageJump
        } else {
            Field::PageSize
        })
    }
    fn field_event(
        &mut self,
        field: Field,
        event: FieldEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match (field, event) {
            (Field::PageJump | Field::PageSize, FieldEvent::Submit) => {
                self.commit_catalog_page(matches!(field, Field::PageJump), w, cx)
            }
            (Field::PageJump | Field::PageSize, FieldEvent::Cancel) => {
                self.fields
                    .view(field)
                    .update(cx, |v, cx| v.sync_value("", cx));
                w.focus(&self.focus, cx);
                cx.notify();
            }
            (Field::Marketplace, FieldEvent::Changed) => {
                self.pages.catalog.pagination.page = 0;
                self.fields
                    .page_jump
                    .update(cx, |v, cx| v.sync_value("", cx));
                cx.notify();
            }
            (Field::Marketplace, FieldEvent::Cancel) => {
                self.fields
                    .marketplace
                    .update(cx, |v, cx| v.reset("", false, cx));
                self.pages.catalog.pagination.page = 0;
                self.fields
                    .page_jump
                    .update(cx, |v, cx| v.sync_value("", cx));
                w.focus(&self.focus, cx);
                cx.notify();
            }
            (_, FieldEvent::Changed) => cx.notify(),
            (Field::TabTitle, FieldEvent::Submit) => self.end_tab_rename(true, w, cx),
            (Field::TabTitle, FieldEvent::Cancel) => self.end_tab_rename(false, w, cx),
            (Field::Sessions, FieldEvent::Cancel) => {
                self.fields
                    .view(field)
                    .update(cx, |v, cx| v.reset("", false, cx));
                self.session_search_open = false;
                self.begin_disclosure("session-search".into(), false, cx);
                w.focus(&self.focus, cx);
                self.changed(cx);
            }
            (_, FieldEvent::Submit) => w.focus(&self.focus, cx),
        }
    }
    pub(super) fn begin_tab_rename(&mut self, id: TabId, w: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.layout.tab_by_id(id) else {
            return;
        };
        if !oxideterm_gpui_shell::tabs::tab_is_renamable(&tab.kind) {
            return;
        }
        self.fields
            .title
            .update(cx, |v, cx| v.reset(&tab.title, true, cx));
        self.fields.renaming = Some(id);
        w.focus(&self.fields.title.read(cx).focus_handle(cx), cx);
        cx.notify();
    }
    fn end_tab_rename(&mut self, commit: bool, w: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.fields.renaming else {
            return;
        };
        if commit {
            let title = self.fields.title.read(cx).text();
            if !rename::can_submit(title) {
                return;
            }
            if self.layout.rename_tab(id, title)
                && let Some(tab) = self.layout.tab_by_id(id)
                && tab.kind != TabKind::Workspace
                && let Some(sid) = tab
                    .root_pane
                    .as_ref()
                    .and_then(|r| r.session_id_for_pane(tab.active_pane_id?))
                && let Some(session) = self.sessions.get_mut(&sid)
            {
                session.title = title.trim().to_owned();
            }
        }
        self.fields.renaming = None;
        if let Some(s) = self.active_session().and_then(|id| self.sessions.get(&id)) {
            w.focus(&s.view.read(cx).focus_handle(cx), cx);
        } else {
            w.focus(&self.focus, cx);
        }
        self.changed(cx);
    }
    pub(super) fn rename_dialog(&self, cx: &Context<Self>) -> Option<AnyElement> {
        self.fields.renaming?;
        Some(rename::dialog(
            &self.tokens,
            &self.i18n,
            self.fields.title.read(cx).text(),
            div()
                .h(px(rename::INPUT_HEIGHT))
                .child(self.fields.title.clone()),
            Self::end_tab_rename,
            cx,
        ))
    }
}
