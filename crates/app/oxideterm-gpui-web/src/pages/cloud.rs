//! The Demo has configuration data but no sync account, credentials, transfers or history.
use super::*;
use oxideterm_gpui_settings_view::cloud_sync::{
    self as view, CLOUD_SYNC_SWITCHER_ID, CloudPage, CloudSyncSection as Section,
    CloudSyncTab as Tab, CloudSyncTextRenderer, SCOPE_FIELDS, ScopeField, cloud_sync_tab_index,
    guide::{self, GuideBackend},
    widgets::*,
};
use oxideterm_gpui_ui::{
    select::{OverlayAnchor, SelectAnchorId, readonly_value_trigger},
    virtual_list::TauriVirtualListSpec,
};
use std::{cell::Cell, collections::HashSet, rc::Rc};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloudSyncBackend {
    Webdav,
    HttpJson,
    Dropbox,
    OneDrive,
    GoogleDrive,
    GithubGist,
    S3,
    Git,
    LocalFile,
}

impl CloudSyncBackend {
    const ALL: [Self; 9] = [
        Self::Webdav,
        Self::HttpJson,
        Self::Dropbox,
        Self::OneDrive,
        Self::GoogleDrive,
        Self::GithubGist,
        Self::Git,
        Self::S3,
        Self::LocalFile,
    ];

    fn label_key(self) -> &'static str {
        match self {
            Self::Webdav => "plugin.cloud_sync.backend.webdav",
            Self::HttpJson => "plugin.cloud_sync.backend.http_json",
            Self::Dropbox => "plugin.cloud_sync.backend.dropbox",
            Self::OneDrive => "plugin.cloud_sync.backend.onedrive",
            Self::GoogleDrive => "plugin.cloud_sync.backend.google_drive",
            Self::GithubGist => "plugin.cloud_sync.backend.github_gist",
            Self::S3 => "plugin.cloud_sync.backend.s3",
            Self::Git => "plugin.cloud_sync.backend.git",
            Self::LocalFile => "plugin.cloud_sync.backend.local_file",
        }
    }

    fn is_local_file(self) -> bool {
        matches!(self, Self::LocalFile)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloudSyncConflictStrategy {
    Merge,
    Replace,
    Skip,
    Rename,
}

impl CloudSyncConflictStrategy {
    const ALL: [Self; 4] = [Self::Merge, Self::Replace, Self::Skip, Self::Rename];

    fn label_key(self) -> &'static str {
        match self {
            Self::Merge => "plugin.cloud_sync.conflict.merge",
            Self::Replace => "plugin.cloud_sync.conflict.replace",
            Self::Skip => "plugin.cloud_sync.conflict.skip",
            Self::Rename => "plugin.cloud_sync.conflict.rename",
        }
    }
}
impl CloudSyncBackend {
    fn guide(self) -> Option<GuideBackend> {
        Some(match self {
            Self::Webdav => GuideBackend::Webdav,
            Self::HttpJson => GuideBackend::HttpJson,
            Self::Dropbox => GuideBackend::Dropbox,
            Self::OneDrive => GuideBackend::OneDrive,
            Self::GoogleDrive => GuideBackend::GoogleDrive,
            Self::GithubGist => GuideBackend::GithubGist,
            Self::Git => GuideBackend::Git,
            Self::S3 => GuideBackend::S3,
            Self::LocalFile => return None,
        })
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Choice {
    Backend(CloudSyncBackend),
    Conflict(CloudSyncConflictStrategy),
}
impl Choice {
    fn anchor(self) -> SelectAnchorId {
        match self {
            Self::Backend(_) => SelectAnchorId::CloudSyncBackend,
            Self::Conflict(_) => SelectAnchorId::CloudSyncConflictStrategy,
        }
    }
    fn label(self) -> &'static str {
        match self {
            Self::Backend(b) => b.label_key(),
            Self::Conflict(c) => c.label_key(),
        }
    }
    fn choices(self) -> Vec<Self> {
        match self {
            Self::Backend(_) => CloudSyncBackend::ALL
                .into_iter()
                .map(Self::Backend)
                .collect(),
            Self::Conflict(_) => CloudSyncConflictStrategy::ALL
                .into_iter()
                .map(Self::Conflict)
                .collect(),
        }
    }
}

pub(super) struct Preview {
    tab: Tab,
    previous: Tab,
    backend: CloudSyncBackend,
    conflict: CloudSyncConflictStrategy,
    scope: HashSet<ScopeField>,
    guide_expanded: bool,
    rows: Vec<Section>,
    list: ListState,
    menu: Option<(Choice, OverlayAnchor, usize)>,
    text: CloudSyncTextRenderer,
}
impl Preview {
    fn new() -> Self {
        let rows = view::sections(Tab::Overview, false, false, false, false);
        Self {
            tab: Tab::Overview,
            previous: Tab::Overview,
            backend: CloudSyncBackend::Webdav,
            conflict: CloudSyncConflictStrategy::Merge,
            scope: SCOPE_FIELDS
                .iter()
                .map(|&(key, _)| key)
                .filter(|key| *key != ScopeField::SensitiveCredentials)
                .collect(),
            guide_expanded: false,
            list: ListState::new(rows.len(), ListAlignment::Top, Self::spec().overdraw())
                .measure_all(),
            rows,
            menu: None,
            text: Rc::new(|_, _, value, color, _| {
                div().text_color(rgb(color)).child(value).into_any_element()
            }),
        }
    }
    fn spec() -> TauriVirtualListSpec {
        TauriVirtualListSpec::new(px(240.), 1)
    }
    fn refresh(&mut self) {
        self.menu = None;
        self.rows = view::sections(self.tab, false, false, false, false);
        if self.backend.is_local_file() {
            self.rows.retain(|s| *s != Section::Guide);
        }
        self.list.reset(self.rows.len());
    }
    fn choose(&mut self, value: Choice) {
        match value {
            Choice::Backend(b) => self.backend = b,
            Choice::Conflict(c) => self.conflict = c,
        }
        self.refresh();
    }
}

impl Workspace {
    fn preview_mut(&mut self) -> &mut Preview {
        self.pages
            .sync
            .get_mut()
            .expect("mounted configuration preview")
    }

    fn close_preview_menu(&mut self, cx: &mut Context<Self>) {
        if self
            .pages
            .sync
            .get_mut()
            .and_then(|p| p.menu.take())
            .is_some()
        {
            cx.notify();
        }
    }

    pub(crate) fn preview_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let Some(p) = self.pages.sync.get_mut() else {
            return false;
        };
        let Some((choice, _, index)) = p.menu.as_mut() else {
            return false;
        };
        let options = choice.choices();
        use oxideterm_gpui_ui::select::{OpenSelectKey, open_select_key};
        if event.keystroke.modifiers.platform || event.keystroke.modifiers.control {
            return true;
        }
        match open_select_key(&event.keystroke.key, *index, options.len()) {
            Some(OpenSelectKey::Dismiss) => p.menu = None,
            Some(OpenSelectKey::Activate(next)) => p.choose(options[next]),
            Some(OpenSelectKey::Highlight(next)) => *index = next,
            None => return true,
        }
        cx.notify();
        true
    }

    pub(crate) fn render_cloud_sync_page(&self, cx: &Context<Self>) -> AnyElement {
        let p = self.pages.sync.get_or_init(Preview::new);
        let overlay = p.menu.and_then(|(choice, anchor, highlight)| {
            let hover = cx.entity();
            let select = cx.entity();
            let close = cx.entity();
            oxideterm_gpui_settings_view::select_menu::select_popup(
                &self.tokens,
                "cloud-sync-select-popup",
                anchor,
                highlight,
                choice
                    .choices()
                    .into_iter()
                    .map(|c| (self.i18n.t(c.label()), c == choice, c)),
                move |index, cx| {
                    hover.update(cx, |h, cx| {
                        if let Some((_, _, old)) = h.preview_mut().menu.as_mut()
                            && *old != index
                        {
                            *old = index;
                            cx.notify();
                        }
                    })
                },
                move |value, cx| {
                    select.update(cx, |h, cx| {
                        h.preview_mut().choose(value);
                        cx.notify();
                    })
                },
                move |_, cx| close.update(cx, Self::close_preview_menu),
            )
        });
        let owner = cx.entity();
        view::render_panel(
            &self.tokens,
            self.window_wallpaper().is_some(),
            p.list.clone(),
            Preview::spec(),
            overlay,
            cx.listener(|h, _, _, cx| h.close_preview_menu(cx)),
            move |i, cx| {
                owner.update(cx, |h, cx| {
                    let p = h.pages.sync.get()?;
                    let section = *p.rows.get(i)?;
                    Some((section, p.rows.len(), h.preview_row(p, section, cx)))
                })
            },
        )
    }

    fn preview_select(
        &self,
        choice: Choice,
        label: &str,
        p: &Preview,
        cx: &Context<Self>,
    ) -> AnyElement {
        let anchor = Rc::new(Cell::new(None));
        let measured = anchor.clone();
        let open = p.menu.is_some_and(|(c, _, _)| choice == c);
        let trigger = cloud_sync_select_trigger(
            &self.tokens,
            open,
            open,
            false,
            div()
                .text_color(rgb(self.tokens.ui.text))
                .child(self.i18n.t(choice.label()))
                .into_any_element(),
            cx.listener(move |h, _, _, cx| {
                if let Some(a) = anchor.get() {
                    let index = choice
                        .choices()
                        .iter()
                        .position(|c| *c == choice)
                        .unwrap_or(0);
                    h.preview_mut().menu = Some((choice, a, index));
                    cx.notify();
                }
                cx.stop_propagation();
            }),
        );
        let owner = cx.weak_entity();
        view::anchored_config_field(
            &self.tokens,
            div().child(self.i18n.t(label)).into_any_element(),
            choice.anchor(),
            trigger,
            move |a, _, cx| {
                measured.set(Some(a));
                if open {
                    let _ = owner.update(cx, |h, cx| {
                        if let Some((source, old, _)) = &mut h.preview_mut().menu
                            && *source == choice
                            && *old != a
                        {
                            *old = a;
                            cx.notify();
                        }
                    });
                }
            },
        )
    }

    fn preview_row(&self, p: &Preview, section: Section, cx: &mut Context<Self>) -> AnyElement {
        let ui = CloudPage {
            tokens: self.tokens,
            i18n: &self.i18n,
            has_background: self.window_wallpaper().is_some(),
            mono_font_family: self.tokens.metrics.markdown_code_font_family.into(),
            selectable_text: &p.text,
        };
        let namespace = "oxideterm-default";
        match section {
            Section::Header => {
                let owner = cx.entity();
                ui.header(
                    p.tab,
                    p.previous,
                    self.segmented_motion
                        .is_active_for(CLOUD_SYNC_SWITCHER_ID, cloud_sync_tab_index(p.tab)),
                    "plugin.cloud_sync.browser_preview",
                    move |tab, _, cx| {
                        owner.update(cx, |h, cx| {
                            let p = h.preview_mut();
                            if tab != p.tab {
                                let old = p.tab;
                                p.previous = old;
                                p.tab = tab;
                                p.refresh();
                                h.begin_segmented_transition(
                                    CLOUD_SYNC_SWITCHER_ID,
                                    cloud_sync_tab_index(old),
                                    cloud_sync_tab_index(tab),
                                    cx,
                                );
                                cx.notify();
                            }
                            cx.stop_propagation();
                        })
                    },
                )
            }
            Section::Status => {
                let card = ui.overview(
                    self.i18n.t(p.backend.label_key()),
                    (!p.backend.is_local_file()).then(|| namespace.to_owned()),
                    None,
                    None,
                    None,
                    cx,
                );
                ui.status_card(card, None, cx)
            }
            Section::RecentHistory | Section::History => {
                ui.history_card(section == Section::RecentHistory, None, None, cx)
            }
            Section::Guide => {
                let Some(backend) = p.backend.guide() else {
                    return div().into_any_element();
                };
                ui.guide(
                    guide::cloud_sync_guide_spec(&backend),
                    format!("{backend:?}"),
                    p.guide_expanded,
                    false,
                    cx.listener(|h, _, _, cx| {
                        let p = h.preview_mut();
                        p.guide_expanded = !p.guide_expanded;
                        if let Some(i) = p.rows.iter().position(|s| *s == Section::Guide) {
                            p.list.splice(i..i + 1, 1);
                        }
                        cx.stop_propagation();
                        cx.notify();
                    }),
                    cx,
                )
            }
            Section::ConfigConnection => {
                let mut storage = vec![self.preview_select(
                    Choice::Backend(p.backend),
                    "plugin.cloud_sync.settings.sync_method",
                    p,
                    cx,
                )];
                if let Some(backend) = p.backend.guide() {
                    for example in guide::cloud_sync_guide_spec(&backend).examples {
                        if !matches!(
                            example.label_key,
                            "plugin.cloud_sync.settings.endpoint"
                                | "plugin.cloud_sync.settings.namespace"
                        ) {
                            continue;
                        }
                        storage.push(cloud_sync_select_field(
                            &self.tokens,
                            div()
                                .child(self.i18n.t(example.label_key))
                                .into_any_element(),
                            readonly_value_trigger(
                                &self.tokens,
                                if example.label_key == "plugin.cloud_sync.settings.namespace" {
                                    namespace.to_owned()
                                } else {
                                    self.i18n.t(example.value_key)
                                },
                            )
                            .into_any_element(),
                            None,
                        ));
                    }
                }
                let conflict = self.preview_select(
                    Choice::Conflict(p.conflict),
                    "plugin.cloud_sync.settings.default_conflict_strategy",
                    p,
                    cx,
                );
                ui.configuration(storage, Vec::new(), vec![conflict], None, None, None, cx)
            }
            Section::ConfigScope => {
                let toggles = SCOPE_FIELDS
                    .iter()
                    .map(|&(field, key)| {
                        let checked = p.scope.contains(&field);
                        (
                            field,
                            cloud_sync_toggle(
                                &self.tokens,
                                key,
                                div().child(self.i18n.t(key)).into_any_element(),
                                checked,
                                cx.listener(move |h, _, _, cx| {
                                    let p = h.preview_mut();
                                    if !p.scope.remove(&field) {
                                        p.scope.insert(field);
                                    }
                                    cx.stop_propagation();
                                    cx.notify();
                                }),
                            ),
                        )
                    })
                    .collect();
                ui.scope(toggles, None, cx)
            }
            _ => div().into_any_element(),
        }
    }
}
