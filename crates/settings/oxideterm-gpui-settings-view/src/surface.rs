use crate::{ConnectionsSettingsPage, SettingsSearchResult, SettingsTab, TerminalSettingsPage};
use gpui::{
    AnyElement, App, Context, Pixels, Point, Rgba, ScrollHandle, SharedString, Task, WeakEntity,
    Window, div, prelude::*, px, rgb, rgba,
};
use oxideterm_gpui_ui::{
    motion::UserSegmentedControlMotionState, scroll::Scrollbar, virtual_list::tauri_virtual_list,
};
use oxideterm_i18n::I18n;
use oxideterm_settings_model::AiSettingsPage;
use oxideterm_settings_model::{
    SETTINGS_SECTION_HEADER_ITEM_COUNT, SettingsDynamicSectionCounts, SettingsSectionId,
};
use oxideterm_theme::ThemeTokens;
use std::{collections::HashMap, rc::Rc};

#[cfg(not(target_family = "wasm"))]
use {
    crate::entity::SettingsWorkspaceEntity,
    gpui::{Entity, Render, Subscription},
    oxideterm_settings_model::settings_tab_section_at,
};
#[cfg(not(target_family = "wasm"))]
mod host;
pub(crate) mod nav;
#[cfg(not(target_family = "wasm"))]
pub(crate) mod pages;
#[cfg(not(target_family = "wasm"))]
pub use host::{
    McpTargetLabel, SettingsDocumentText, SettingsSurfaceHost, settings_controls_source,
};
#[cfg(not(target_family = "wasm"))]
mod desktop_layout;
mod search_filter;
mod section_cache;

#[cfg(not(target_family = "wasm"))]
pub use desktop_layout::SettingsSectionLayout;
#[cfg(not(target_family = "wasm"))]
pub use pages::{
    KnowledgePageData, PreparedSettingsPage, SettingsPageAction, SettingsPageData,
    SettingsPageFrame, SettingsPageWindowAction, TriggerPageRuntime,
};
pub use section_cache::SettingsSectionList;
mod portable;
pub use crate::known_hosts_page::{PortableKnownHostEntry, PortableKnownHostsSnapshot};
pub use portable::{
    BrowserWallpaperGallery, PortableKnowledgeLibrary, PortableKnownHostsAction,
    PortableProxyProbe, PortableSettingsChanged, PortableSettingsSurface, WallpaperAction,
    WallpaperTile,
};

pub struct SettingsSurfaceFrame {
    pub tokens: ThemeTokens,
    pub i18n: I18n,
    pub has_background: bool,
    pub ui_font: SharedString,
    pub counts: SettingsDynamicSectionCounts,
    pub signatures: Vec<u64>,
    pub divider: Rgba,
    pub groups: Vec<Vec<SettingsTab>>,
}

/// The application supplies data and window operations; the surface owns page layout.
#[cfg(not(target_family = "wasm"))]
pub struct SettingsSurfaceBindings {
    pub frame: Rc<dyn Fn(&App) -> Option<SettingsSurfaceFrame>>,
    pub page: Rc<
        dyn for<'a> Fn(
            SettingsSectionId,
            Option<PreparedSettingsPage>,
            &'a App,
        ) -> Option<SettingsPageFrame<'a>>,
    >,
    pub prepare_page: Rc<dyn Fn(SettingsSectionId, &mut App) -> Option<PreparedSettingsPage>>,
    pub scrolled: Rc<dyn Fn(&mut App)>,
    pub keybinding_note: Rc<dyn Fn(String, u32, &mut App) -> Option<AnyElement>>,
    pub dispatch: Rc<dyn Fn(SettingsSurfaceRequest, &mut Window, &mut App)>,
    pub search_field: Rc<dyn Fn(&str, bool, &App) -> Option<AnyElement>>,
    pub knowledge_available: Rc<dyn Fn(&App) -> bool>,
}

pub enum SettingsSurfaceRequest {
    ToggleSearch,
    ClearSearch,
    SearchResult(SettingsSearchResult),
    OpenNavigationEditor,
    SelectedTab(SettingsTab),
    Tooltip(String, Option<Point<Pixels>>),
}

#[cfg(not(target_family = "wasm"))]
pub struct SettingsSurfaceView {
    settings: Entity<SettingsWorkspaceEntity>,
    bindings: SettingsSurfaceBindings,
    _settings_changed: Subscription,
    navigation: NavigationState,
    search_filter: search_filter::SettingsSearchFilter,
}

#[cfg(not(target_family = "wasm"))]
impl SettingsSurfaceView {
    pub fn handle_scroll_key(
        &self,
        key: &gpui::Keystroke,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let settings = self.settings.read(cx);
        if !self.navigation.scroll_key(
            key,
            settings.settings_search_open(),
            settings.section_list.state(),
            window,
        ) {
            return false;
        }
        cx.notify();
        true
    }

    pub fn follow_knowledge_progress<T: 'static>(
        &self,
        source: &Entity<T>,
        cx: &mut Context<Self>,
    ) {
        cx.observe(source, |surface, _, cx| {
            if surface.settings.read(cx).route_snapshot().active_tab == SettingsTab::Knowledge {
                cx.notify();
            }
        })
        .detach();
    }

    pub fn new(
        settings: Entity<SettingsWorkspaceEntity>,
        bindings: SettingsSurfaceBindings,
        cx: &mut Context<Self>,
    ) -> Self {
        let settings_changed = cx.observe(&settings, |view, settings, cx| {
            let state = settings.read(cx);
            let query = if state.settings_search_open() {
                state.settings_search_query().trim()
            } else {
                ""
            };
            if query != view.search_filter.observed_query() {
                view.queue_search_filter(query.to_owned(), cx);
            }
            cx.notify();
        });
        Self {
            settings,
            bindings,
            _settings_changed: settings_changed,
            navigation: Default::default(),
            search_filter: Default::default(),
        }
    }
}

#[derive(Default)]
struct NavigationState {
    sidebar_active: Rc<std::cell::Cell<bool>>,
    nav_scroll: ScrollHandle,
    search_scroll: ScrollHandle,
    motion: UserSegmentedControlMotionState,
    tasks: HashMap<&'static str, Task<()>>,
}

impl NavigationState {
    fn scroll_key(
        &self,
        key: &gpui::Keystroke,
        search: bool,
        list: &gpui::ListState,
        window: &Window,
    ) -> bool {
        let Some(key) = oxideterm_gpui_ui::scroll::ScrollKey::from_keystroke(key) else {
            return false;
        };
        let sidebar = if search {
            &self.search_scroll
        } else {
            &self.nav_scroll
        };
        if self.sidebar_active.get() && sidebar.max_offset().y > px(0.) {
            key.scroll_handle(sidebar, window.line_height())
        } else {
            key.scroll_list(list, window.line_height())
        }
    }
}

trait SettingsRouteOwner: Sized + 'static {
    fn navigation_mut(&mut self) -> &mut NavigationState;
    fn active_tab(&self, cx: &App) -> SettingsTab;
    fn select_tab(&mut self, tab: SettingsTab, window: &mut Window, cx: &mut Context<Self>);

    fn animate_route(
        &mut self,
        id: &'static str,
        tokens: &ThemeTokens,
        target_index: usize,
        offset: Option<f32>,
        cx: &mut Context<Self>,
    ) {
        let navigation = self.navigation_mut();
        let Some(motion) = oxideterm_gpui_ui::segmented_control_motion(tokens) else {
            navigation.motion.clear(id);
            navigation.tasks.remove(id);
            return;
        };
        let generation = navigation
            .motion
            .begin_with_vertical_offset(id, target_index, offset);
        let task = cx.spawn(async move |view, cx| {
            cx.background_executor().timer(motion.duration).await;
            let _ = view.update(cx, |view, cx| {
                if view.navigation_mut().motion.finish(id, generation) {
                    cx.notify();
                }
            });
        });
        navigation.tasks.insert(id, task);
    }
}

#[cfg(not(target_family = "wasm"))]
impl SettingsRouteOwner for SettingsSurfaceView {
    fn navigation_mut(&mut self) -> &mut NavigationState {
        &mut self.navigation
    }

    fn active_tab(&self, cx: &App) -> SettingsTab {
        self.settings.read(cx).route_snapshot().active_tab
    }

    fn select_tab(&mut self, tab: SettingsTab, window: &mut Window, cx: &mut Context<Self>) {
        self.settings
            .update(cx, |settings, cx| settings.set_active_tab(tab, cx));
        (self.bindings.dispatch)(SettingsSurfaceRequest::SelectedTab(tab), window, cx);
    }
}

const TERMINAL_PAGE_SWITCHER: &str = "terminal-settings-page-switcher";

#[derive(Clone, Copy)]
enum Subpage {
    Connections(ConnectionsSettingsPage),
    Terminal(TerminalSettingsPage),
    Ai(AiSettingsPage),
}

fn section_switcher<T: SettingsRouteOwner>(
    frame: &SettingsSurfaceFrame,
    section: SettingsSectionId,
    owner: &WeakEntity<T>,
    visible: impl Fn(SettingsTab, SettingsDynamicSectionCounts) -> bool,
    select: impl Fn(&mut T, Subpage, &mut Context<T>) -> bool + Copy + 'static,
) -> Option<AnyElement> {
    let counts = frame.counts;
    Some(match section {
        SettingsSectionId::ConnectionsPageSwitcher => page_switcher(
            frame,
            "connections-settings-page-switcher",
            ConnectionsSettingsPage::all()
                .iter()
                .copied()
                .filter(|page| {
                    visible(
                        SettingsTab::Connections,
                        SettingsDynamicSectionCounts {
                            connections_page: *page,
                            ..counts
                        },
                    )
                }),
            counts.connections_page,
            ConnectionsSettingsPage::label_key,
            move |s, p, cx| select(s, Subpage::Connections(p), cx),
            owner,
        ),
        SettingsSectionId::TerminalPageSwitcher => page_switcher(
            frame,
            TERMINAL_PAGE_SWITCHER,
            TerminalSettingsPage::all().iter().copied().filter(|page| {
                visible(
                    SettingsTab::Terminal,
                    SettingsDynamicSectionCounts {
                        terminal_page: *page,
                        ..counts
                    },
                )
            }),
            counts.terminal_page,
            TerminalSettingsPage::label_key,
            move |s, p, cx| select(s, Subpage::Terminal(p), cx),
            owner,
        ),
        SettingsSectionId::AiPageSwitcher => page_switcher(
            frame,
            "ai-settings-page-switcher",
            AiSettingsPage::all().iter().copied().filter(|page| {
                visible(
                    SettingsTab::Ai,
                    SettingsDynamicSectionCounts {
                        ai_page: *page,
                        ..counts
                    },
                )
            }),
            counts.ai_page,
            AiSettingsPage::label_key,
            move |s, p, cx| select(s, Subpage::Ai(p), cx),
            owner,
        ),
        _ => return None,
    })
}

fn page_switcher<T: SettingsRouteOwner, Page: Copy + Eq + 'static>(
    frame: &SettingsSurfaceFrame,
    id: &'static str,
    pages: impl Iterator<Item = Page>,
    current: Page,
    label: impl Fn(Page) -> &'static str,
    set_page: impl Fn(&mut T, Page, &mut Context<T>) -> bool + Copy + 'static,
    view: &WeakEntity<T>,
) -> AnyElement {
    let tokens = frame.tokens;
    let theme = tokens.ui;
    let hover_alpha = if frame.has_background { 0x99 } else { 0xcc };
    let items = pages
        .map(|page| {
            let view = view.clone();
            let title = label(page);
            let active = page == current;
            // Anchor sub-page tabs directly on the header baseline rule so
            // navigation stays unmistakable without a heavy boxed container.
            div()
                .relative()
                .flex_none()
                .pb(px(tokens.spacing.two))
                .cursor_pointer()
                .debug_selector(move || title.into())
                .on_mouse_down(gpui::MouseButton::Left, move |_, _, cx| {
                    let _ = view.update(cx, |view, cx| {
                        let _ = set_page(view, page, cx);
                    });
                })
                .child(
                    div()
                        .px(px(tokens.metrics.ui_tabs_trigger_padding_x))
                        .py(px(tokens.metrics.ui_tabs_trigger_padding_y))
                        .rounded(px(tokens.radii.md))
                        .whitespace_nowrap()
                        .text_size(px(tokens.metrics.ui_text_sm))
                        .line_height(px(tokens.metrics.ui_text_sm + 6.0))
                        .font_weight(if active {
                            gpui::FontWeight::SEMIBOLD
                        } else {
                            gpui::FontWeight::MEDIUM
                        })
                        .text_color(if active {
                            rgb(theme.accent)
                        } else {
                            rgb(theme.text_secondary)
                        })
                        .hover(move |pill| {
                            if active {
                                pill
                            } else {
                                pill.bg(rgba((theme.bg_hover << 8) | hover_alpha))
                                    .text_color(rgb(theme.text))
                            }
                        })
                        .child(frame.i18n.t(title)),
                )
                .when(active, |tab| {
                    tab.child(
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .bottom(px(-1.0))
                            .h(px(tokens.metrics.tab_active_accent_height))
                            .rounded_full()
                            .bg(rgb(theme.accent)),
                    )
                })
                .into_any_element()
        })
        .collect::<Vec<_>>();
    if items.len() <= 1 {
        return div().into_any_element();
    }
    div()
        .id(id)
        .w_full()
        .min_w(px(0.0))
        .flex()
        .flex_wrap()
        .items_end()
        .gap(px(tokens.spacing.two))
        .border_b_1()
        .border_color(rgba((theme.border << 8) | 0x80))
        .font_family(frame.ui_font.clone())
        .children(items)
        .into_any_element()
}

#[cfg(not(target_family = "wasm"))]
impl Render for SettingsSurfaceView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(frame) = (self.bindings.frame)(cx) else {
            return div().into_any_element();
        };
        let settings = self.settings.read(cx);
        let tab = settings.route_snapshot().active_tab;
        settings
            .section_list
            .sync(tab, frame.counts, &frame.signatures);
        let state = settings.section_list.state().clone();
        let cached;
        let search = if settings.settings_search_open() {
            let query = settings.settings_search_query();
            cached = self.search_filter.results(&frame.i18n);
            Some(nav::SearchPanel {
                query,
                input: (self.bindings.search_field)(
                    query,
                    settings.settings_entity_focused_input()
                        == Some(crate::SettingsInput::SettingsSearch),
                    cx,
                ),
                results: cached
                    .iter()
                    .filter(|result| {
                        result.section != SettingsSectionId::KnowledgeDocuments
                            || (self.bindings.knowledge_available)(cx)
                    })
                    .collect(),
            })
        } else {
            None
        };
        let navigation = nav::Sidebar {
            state: &self.navigation,
            owner: cx.entity().downgrade(),
            active_tab: tab,
            dispatch: self.bindings.dispatch.clone(),
            desktop_toolbar: true,
        }
        .render(&frame, search);
        let page = self.bindings.page.clone();
        let prepare_page = self.bindings.prepare_page.clone();
        let settings_owner = self.settings.clone();
        let scrolled = self.bindings.scrolled.clone();
        let keybinding_note = self.bindings.keybinding_note.clone();
        let view = cx.entity().downgrade();
        let tokens = frame.tokens;
        let has_background = frame.has_background;
        let counts = frame.counts;
        // Pin one live preview card at the top of the Appearance page so Theme
        // and Background controls share a single always-visible preview stage.
        let pinned_preview = (tab == SettingsTab::Appearance
            && self.settings.read(cx).theme_editor().is_none())
        .then(
            || match prepare_page(SettingsSectionId::AppearanceTheme, cx) {
                Some(PreparedSettingsPage::ThemePreview(preview)) => Some(preview),
                _ => None,
            },
        )
        .flatten();
        let content = settings_content(
            frame,
            tab,
            state,
            pinned_preview,
            move |index| settings_tab_section_at(tab, index, counts),
            move |s, color, cx| keybinding_note(s, color, cx),
            move |cx| scrolled(cx),
            move |frame, id, cx| {
                if let Some(switcher) = section_switcher(
                    frame,
                    id,
                    &view,
                    |_, _| true,
                    |view, page, cx| {
                        view.settings.update(cx, |state, cx| match page {
                            Subpage::Connections(page) => state.set_connections_page(page, cx),
                            Subpage::Terminal(page) => state.set_terminal_page(page, cx),
                            Subpage::Ai(page) => state.set_ai_page(page, cx),
                        })
                    },
                ) {
                    return switcher;
                }

                let prepared = prepare_page(id, cx);
                if let Some(page) = page(id, prepared, cx) {
                    page.render(&settings_owner, id, cx)
                } else {
                    div().into_any_element()
                }
            },
            cx,
        );
        settings_layout(
            &tokens,
            has_background,
            &self.navigation,
            navigation,
            content,
        )
        .into_any_element()
    }
}

fn settings_content(
    frame: SettingsSurfaceFrame,
    tab: SettingsTab,
    state: gpui::ListState,
    pinned_preview: Option<AnyElement>,
    section_at: impl Fn(usize) -> Option<SettingsSectionId> + 'static,
    keybinding_note: impl Fn(String, u32, &mut App) -> Option<AnyElement> + 'static,
    scrolled: impl Fn(&mut App) + 'static,
    mut render_section: impl FnMut(&SettingsSurfaceFrame, SettingsSectionId, &mut App) -> AnyElement
    + 'static,
    cx: &mut App,
) -> AnyElement {
    let tokens = frame.tokens;
    // Use one shared cap across all settings pages so switching tabs never
    // shifts the header rule or card edges horizontally.
    let content_max_width = tokens.metrics.settings_content_max_width;
    let count = state.item_count();
    let scrollbar = Scrollbar::for_list(&state).id("settings-content-scrollbar");
    let has_page_switcher = matches!(
        section_at(0),
        Some(
            SettingsSectionId::ConnectionsPageSwitcher
                | SettingsSectionId::TerminalPageSwitcher
                | SettingsSectionId::AiPageSwitcher
        )
    );
    let has_pinned_preview = pinned_preview.is_some();
    let pinned_stage = pinned_preview.map(|preview| {
        let padding = tokens.metrics.settings_content_padding;
        div()
            .flex_none()
            .w_full()
            .min_w(px(0.0))
            .px(px(padding))
            .pt(px(padding))
            .pb(px(tokens.spacing.three))
            .border_b_1()
            .border_color(rgba((tokens.ui.border << 8) | 0x66))
            .child(
                div()
                    .w_full()
                    .min_w(px(0.0))
                    .max_w(px(content_max_width))
                    .mx_auto()
                    .flex()
                    .flex_col()
                    .gap(px(tokens.spacing.three))
                    .child(page_header(&frame, tab, false, &keybinding_note, cx))
                    .child(preview),
            )
    });
    let rows = tauri_virtual_list(
        state,
        SettingsSectionList::spec(tab),
        move |index, _, cx| {
            let section = index
                .checked_sub(SETTINGS_SECTION_HEADER_ITEM_COUNT)
                .and_then(&section_at);
            if has_pinned_preview && index == 0 {
                // Keep header slot height minimal while preserving section indices
                // for search-to-section jump targeting.
                return div()
                    .w_full()
                    .h(px(tokens.spacing.three))
                    .into_any_element();
            }
            let row = match section {
                Some(id) => render_section(&frame, id, cx),
                None if index == 0 => {
                    page_header(&frame, tab, !has_page_switcher, &keybinding_note, cx)
                }
                None => div().into_any_element(),
            };
            let padding = tokens.metrics.settings_content_padding;
            div()
                .w_full()
                .min_w(px(0.0))
                .debug_selector(move || format!("{section:?}"))
                .px(px(padding))
                .pb(px(if index + 1 == count {
                    padding
                } else if index == 0 && has_page_switcher {
                    tokens.spacing.three
                } else {
                    tokens.metrics.settings_page_gap
                }))
                .when(index == 0, |item| item.pt(px(padding)))
                .child(
                    // Fill compact/medium panes completely while capping ultrawide
                    // viewports to a comfortable centered reading measure.
                    div()
                        .w_full()
                        .min_w(px(0.0))
                        .max_w(px(content_max_width))
                        .mx_auto()
                        .child(row),
                )
                .into_any_element()
        },
    );
    let scroll_region = div()
        .id("settings-content-scroll")
        .flex_1()
        .w_full()
        .min_w(px(0.0))
        .min_h(px(0.0))
        .on_scroll(move |_, _, cx| scrolled(cx))
        .relative()
        .child(rows)
        .child(scrollbar);
    let body = div()
        .size_full()
        .min_w(px(0.0))
        .min_h(px(0.0))
        .flex()
        .flex_col()
        .when_some(pinned_stage, |body, stage| body.child(stage))
        .child(scroll_region);
    div()
        .flex_1()
        .min_w(px(0.0))
        .min_h(px(0.0))
        .relative()
        .child(oxideterm_gpui_ui::motion::fade_in(
            &tokens,
            SharedString::from(format!("settings-page-{tab:?}")),
            body,
            oxideterm_gpui_ui::motion::MotionDuration::Micro,
        ))
        .into_any_element()
}

fn settings_layout(
    tokens: &ThemeTokens,
    has_background: bool,
    state: &NavigationState,
    navigation: AnyElement,
    content: AnyElement,
) -> gpui::Div {
    let sidebar_active = state.sidebar_active.clone();
    div()
        .capture_any_mouse_down(move |_, _, _| sidebar_active.set(false))
        .size_full()
        .relative()
        .flex()
        .flex_row()
        .bg(if has_background {
            rgba(0x00000000)
        } else {
            rgb(tokens.ui.bg)
        })
        .text_color(rgb(tokens.ui.text))
        .child(navigation)
        .child(content)
}

fn page_header(
    frame: &SettingsSurfaceFrame,
    tab: SettingsTab,
    show_divider: bool,
    keybinding_note: &dyn Fn(String, u32, &mut App) -> Option<AnyElement>,
    cx: &mut App,
) -> AnyElement {
    let tokens = frame.tokens;
    let size = tokens.metrics.ui_text_2xl;
    let description_size = tokens.metrics.ui_text_sm;
    let header = div()
        .w_full()
        .min_w(px(0.0))
        .flex()
        .flex_col()
        .gap(px(tokens.spacing.two))
        .font_family(frame.ui_font.clone())
        .child(
            div()
                .w_full()
                .min_w(px(0.0))
                .text_size(px(size))
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(rgb(tokens.ui.text_heading))
                .line_height(px(size + 6.0))
                .child(frame.i18n.t(tab.title_key())),
        )
        .child(
            div()
                .w_full()
                .min_w(px(0.0))
                .text_size(px(description_size))
                .text_color(rgb(tokens.ui.text_muted))
                .line_height(px(description_size + 6.0))
                .child(frame.i18n.t(tab.description_key())),
        )
        .when(tab == SettingsTab::Keybindings, |header| {
            let note = keybinding_note(
                frame.i18n.t("settings_view.keybindings.intl_keyboard_note"),
                tokens.ui.text_muted,
                cx,
            );
            header.child(
                div()
                    .mt(px(2.0))
                    .w_full()
                    .min_w(px(0.0))
                    .text_size(px(tokens.metrics.ui_text_xs))
                    .text_color(rgba((tokens.ui.text_muted << 8) | 0xb3))
                    .line_height(px((tokens.metrics.ui_text_xs + 4.0).max(16.0)))
                    .children(note),
            )
        });
    div()
        .w_full()
        .relative()
        .flex()
        .flex_col()
        .gap(px(tokens.spacing.three + tokens.spacing.one))
        .child(header)
        .when(show_divider, |container| {
            container.child(
                div()
                    .h(px(1.0))
                    .w_full()
                    .bg(rgba((tokens.ui.border << 8) | 0x66)),
            )
        })
        .into_any_element()
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use super::*;
    use gpui::AppContext;
    use oxideterm_i18n::Locale;
    use std::time::Duration;

    #[gpui::test]
    fn settings_search_filters_only_the_latest_query_after_the_delay(
        cx: &mut gpui::TestAppContext,
    ) {
        let settings = cx.new(SettingsWorkspaceEntity::new);
        let surface = cx.new(|cx| {
            SettingsSurfaceView::new(
                settings.clone(),
                SettingsSurfaceBindings {
                    frame: Rc::new(|_| None),
                    page: Rc::new(|_, _, _| None),
                    prepare_page: Rc::new(|_, _| None),
                    scrolled: Rc::new(|_| {}),
                    keybinding_note: Rc::new(|_, _, _| None),
                    dispatch: Rc::new(|_, _, _| {}),
                    search_field: Rc::new(|_, _, _| None),
                    knowledge_available: Rc::new(|_| false),
                },
                cx,
            )
        });
        let input = crate::SettingsInput::SettingsSearch;
        settings.update(cx, |settings, cx| {
            settings.open_settings_search(cx);
            assert!(settings.focus_settings_entity_input(input, cx));
            assert!(settings.replace_settings_entity_input(input, None, "Semantic Search", cx));
        });
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_millis(80));
        settings.update(cx, |settings, cx| {
            assert!(settings.replace_settings_entity_input(
                input,
                Some(0.."Semantic Search".len()),
                "MCP Servers",
                cx,
            ));
        });
        cx.run_until_parked();
        let locale = I18n::new(Locale::En);
        let first = |cx: &mut gpui::TestAppContext| {
            surface.read_with(cx, |view, _| {
                view.search_filter
                    .results(&locale)
                    .first()
                    .map(|result| result.section)
            })
        };
        cx.executor().advance_clock(Duration::from_millis(50));
        cx.run_until_parked();
        assert_eq!(first(cx), None);
        cx.executor().advance_clock(Duration::from_millis(80));
        cx.run_until_parked();
        assert_eq!(first(cx), Some(SettingsSectionId::AiToolsMcpServers));

        settings.update(cx, |settings, cx| {
            settings.clear_settings_search_query(cx);
        });
        assert_eq!(first(cx), None);
    }

    #[gpui::test]
    fn terminal_subpage_click_replaces_rows_without_dispatching_to_the_host(
        cx: &mut gpui::TestAppContext,
    ) {
        let settings = cx.new(SettingsWorkspaceEntity::new);
        settings.update(cx, |state, cx| {
            state.set_active_tab(SettingsTab::Terminal, cx)
        });
        let (_, cx) = cx.add_window_view(|_, cx| {
            let state = settings.clone();
            SettingsSurfaceView::new(
                settings.clone(),
                SettingsSurfaceBindings {
                    frame: Rc::new(move |cx| {
                        let route = state.read(cx).route_snapshot();
                        let counts = SettingsDynamicSectionCounts {
                            connections_page: route.connections_page,
                            terminal_page: route.terminal_page,
                            ai_page: route.ai_page,
                            visible_keybinding_scope_count: 0,
                            knowledge_has_error: false,
                            knowledge_has_selected_collection: false,
                        };
                        Some(SettingsSurfaceFrame {
                            tokens: oxideterm_theme::default_tokens(),
                            i18n: I18n::new(Locale::En),
                            has_background: false,
                            ui_font: ".SystemUIFont".into(),
                            counts,
                            signatures: (0
                                ..oxideterm_settings_model::settings_section_list_item_count(
                                    route.active_tab,
                                    counts,
                                ) as u64)
                                .collect(),
                            divider: rgb(0xcccccc),
                            groups: vec![vec![SettingsTab::Terminal]],
                        })
                    }),
                    page: Rc::new(|_, _, _| None),
                    prepare_page: Rc::new(|_, _| None),
                    scrolled: Rc::new(|_| {}),
                    keybinding_note: Rc::new(|_, _, _| None),
                    dispatch: Rc::new(|request, _, _| {
                        assert!(matches!(request, SettingsSurfaceRequest::Tooltip(..)));
                    }),
                    search_field: Rc::new(|_, _, _| None),
                    knowledge_available: Rc::new(|_| false),
                },
                cx,
            )
        });
        cx.simulate_resize(gpui::size(px(1280.0), px(750.0)));
        cx.update(|window, app| window.draw(app).clear(app));
        assert!(cx.debug_bounds("Some(TerminalDisplayFont)").is_some());
        let transfer = cx
            .debug_bounds(TerminalSettingsPage::Transfer.label_key())
            .unwrap();
        cx.simulate_mouse_down(
            transfer.center(),
            gpui::MouseButton::Left,
            gpui::Modifiers::default(),
        );
        cx.update(|window, app| window.draw(app).clear(app));
        assert_eq!(
            settings.read_with(cx, |state, _| state.route_snapshot().terminal_page),
            TerminalSettingsPage::Transfer
        );
        assert!(cx.debug_bounds("Some(TerminalLoggingSession)").is_some());
        assert!(cx.debug_bounds("Some(TerminalDisplayFont)").is_none());
    }
}
