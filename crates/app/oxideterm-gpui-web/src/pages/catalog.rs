use super::*;
use futures::StreamExt;
use oxideterm_gpui_settings_view::plugin_manager::SORT_ORDERS;
use oxideterm_gpui_settings_view::plugin_manager::{
    Listing, PLUGIN_MANAGER_SWITCHER_ID, PluginPage, PluginPagination, PluginSection,
    parse_plugin_page_size, tab_index,
};
use oxideterm_gpui_ui::select;
use oxideterm_plugin_manifest::{NativePluginRegistryEntry as Entry, catalog};
use std::collections::HashSet;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;
use web_sys::{AbortController, Request, RequestInit, Response};

pub(crate) struct Catalog {
    entries: Option<Vec<Entry>>,
    request: Option<Task<()>>,
    failed: bool,
    tag: Option<String>,
    expanded: HashSet<String>,
    sort: PluginMarketplaceSort,
    menu: Option<(select::OverlayAnchor, usize)>,
    pub(crate) pagination: PluginPagination,
}

impl Default for Catalog {
    fn default() -> Self {
        Self {
            entries: None,
            request: None,
            failed: false,
            tag: None,
            expanded: Default::default(),
            sort: PluginMarketplaceSort::Name,
            menu: None,
            pagination: Default::default(),
        }
    }
}

impl Catalog {
    pub(crate) fn cancel(&mut self) {
        self.menu = None;
        self.request.take();
    }
    fn sort_entries(&mut self) {
        if let Some(entries) = &mut self.entries {
            catalog::sort_entries(entries, |e| match self.sort {
                PluginMarketplaceSort::Name => None,
                PluginMarketplaceSort::RecentUpdates => e.latest_release_at.as_deref(),
                PluginMarketplaceSort::NewestListings => e.listed_at.as_deref(),
            });
        }
    }
}

async fn fetch_catalog() -> Result<Vec<Entry>, ()> {
    struct Fetch(AbortController);
    impl Drop for Fetch {
        fn drop(&mut self) {
            self.0.abort();
        }
    }
    let fetch = Fetch(AbortController::new().map_err(|_| ())?);
    let opts = RequestInit::new();
    opts.set_signal(Some(&fetch.0.signal()));
    opts.set_credentials(web_sys::RequestCredentials::Omit);
    opts.set_referrer_policy(web_sys::ReferrerPolicy::NoReferrer);
    opts.set_redirect(web_sys::RequestRedirect::Error);
    let req =
        Request::new_with_str_and_init(catalog::OFFICIAL_NATIVE_PLUGIN_REGISTRY_V2_URL, &opts)
            .map_err(|_| ())?;
    let resp: Response = JsFuture::from(web_sys::window().ok_or(())?.fetch_with_request(&req))
        .await
        .map_err(|_| ())?
        .dyn_into()
        .map_err(|_| ())?;
    if !resp.ok() {
        return Err(());
    }
    let mut reader = wasm_streams::ReadableStream::from_raw(resp.body().ok_or(())?).into_stream();
    let mut bytes = Vec::new();
    while let Some(chunk) = reader.next().await {
        let chunk = chunk
            .map_err(|_| ())?
            .dyn_into::<js_sys::Uint8Array>()
            .map_err(|_| ())?;
        if bytes.len() as u64 + u64::from(chunk.length()) > catalog::MAX_CATALOG_BYTES {
            return Err(());
        }
        let offset = bytes.len();
        bytes.resize(offset + chunk.length() as usize, 0);
        chunk.copy_to(&mut bytes[offset..]);
    }
    catalog::read_summaries(&bytes).ok_or(())
}

impl Workspace {
    pub(crate) fn ensure_plugin_catalog(&mut self, cx: &mut Context<Self>) {
        if self.pages.catalog.entries.is_none() && !self.pages.catalog.failed {
            self.refresh_plugin_catalog(cx);
        }
    }
    fn refresh_plugin_catalog(&mut self, cx: &mut Context<Self>) {
        let c = &mut self.pages.catalog;
        if c.request.is_some() {
            return;
        }
        c.failed = false;
        c.request = Some(cx.spawn(async |owner, cx| {
            let result = fetch_catalog().await;
            let _ = owner.update(cx, |h, cx| {
                let c = &mut h.pages.catalog;
                c.request = None;
                match result {
                    Ok(entries) => {
                        c.expanded.retain(|id| entries.iter().any(|e| &e.id == id));
                        if c.tag.is_some()
                            && !entries.iter().any(|e| {
                                catalog::tag_matches(
                                    e.tags.as_deref().unwrap_or_default(),
                                    c.tag.as_deref(),
                                )
                            })
                        {
                            c.tag = None;
                        }
                        c.entries = Some(entries);
                        c.sort_entries();
                    }
                    Err(()) => c.failed = true,
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(crate) fn render_plugin_manager_page(&self, cx: &Context<Self>) -> AnyElement {
        let owner = cx.entity();
        let overlay = self.pages.catalog.menu.and_then(|(anchor, index)| {
            let hover = cx.entity();
            let select = cx.entity();
            let dismiss = cx.entity();
            oxideterm_gpui_settings_view::select_menu::select_popup(
                &self.tokens,
                "plugin-sort-menu",
                anchor,
                index,
                SORT_ORDERS.into_iter().map(|s| {
                    (
                        self.plugin_page().sort_label(s),
                        s == self.pages.catalog.sort,
                        s,
                    )
                }),
                move |i, cx| {
                    hover.update(cx, |h, cx| {
                        if let Some((_, old)) = h.pages.catalog.menu.as_mut()
                            && *old != i
                        {
                            *old = i;
                            cx.notify();
                        }
                    })
                },
                move |sort, cx| select.update(cx, |h, cx| h.choose_sort(sort, cx)),
                move |_, cx| dismiss.update(cx, Self::close_sort),
            )
        });
        let has_background = self.window_wallpaper().is_some();
        let content = self.plugin_page().render(
            self.pages
                .plugin_list
                .get_or_init(|| PluginPage::list_state(has_background))
                .clone(),
            has_background,
            cx.listener(|h, _, _, cx| h.close_sort(cx)),
            move |slot, cx| owner.update(cx, |h, cx| h.catalog_section(slot, cx)),
        );
        div()
            .relative()
            .size_full()
            .child(content)
            .children(overlay)
            .into_any_element()
    }

    fn close_sort(&mut self, cx: &mut Context<Self>) {
        if self.pages.catalog.menu.take().is_some() {
            cx.notify();
        }
    }

    fn choose_sort(&mut self, sort: PluginMarketplaceSort, cx: &mut Context<Self>) {
        let c = &mut self.pages.catalog;
        c.menu = None;
        c.sort = sort;
        c.sort_entries();
        c.pagination.page = 0;
        self.plugin_page_field(true)
            .update(cx, |v, cx| v.sync_value("", cx));
        cx.notify();
    }

    pub(crate) fn catalog_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let Some((_, i)) = self.pages.catalog.menu.as_mut() else {
            return false;
        };
        use oxideterm_gpui_ui::select::{OpenSelectKey, open_select_key};
        if event.keystroke.modifiers.platform || event.keystroke.modifiers.control {
            return true;
        }
        match open_select_key(&event.keystroke.key, *i, SORT_ORDERS.len()) {
            Some(OpenSelectKey::Dismiss) => self.close_sort(cx),
            Some(OpenSelectKey::Activate(next)) => self.choose_sort(SORT_ORDERS[next], cx),
            Some(OpenSelectKey::Highlight(next)) => *i = next,
            None => return true,
        }
        cx.notify();
        true
    }

    fn plugin_page(&self) -> PluginPage<'_> {
        PluginPage {
            tokens: self.tokens,
            i18n: &self.i18n,
        }
    }

    fn catalog_section(&self, slot: PluginSection, cx: &mut Context<Self>) -> AnyElement {
        let ui = self.plugin_page();
        let active = self.pages.plugin_tab;
        let market = active == PluginManagerTab::Marketplace;
        let catalog = &self.pages.catalog;
        match slot {
            PluginSection::Header => {
                let owner = cx.entity();
                let moving = self
                    .segmented_motion
                    .is_active_for(PLUGIN_MANAGER_SWITCHER_ID, tab_index(active));
                ui.header(
                    active,
                    self.pages.plugin_previous_tab,
                    0,
                    0,
                    self.window_wallpaper().is_some(),
                    moving,
                    market.then_some("plugin.browser_catalog_description"),
                    move |tab, _, cx| {
                        owner.update(cx, |h, cx| {
                            let previous = h.pages.plugin_tab;
                            if previous != tab {
                                h.pages.plugin_previous_tab = previous;
                                h.pages.plugin_tab = tab;
                                h.begin_segmented_transition(
                                    PLUGIN_MANAGER_SWITCHER_ID,
                                    tab_index(previous),
                                    tab_index(tab),
                                    cx,
                                );
                            }
                            if tab == PluginManagerTab::Marketplace {
                                h.ensure_plugin_catalog(cx);
                            }
                            cx.stop_propagation();
                            cx.notify();
                        });
                    },
                )
            }
            PluginSection::Actions => ui
                .actions(0, 0, |row| {
                    row.when(market, |row| {
                        row.child(ui.action(
                            LucideIcon::ExternalLink,
                            self.i18n.t("plugin.marketplace_repository"),
                            false,
                            |_, _, cx| {
                                cx.open_url(OFFICIAL_PLUGIN_MARKETPLACE_HOME);
                                cx.stop_propagation();
                            },
                        ))
                        .child(ui.action(
                            LucideIcon::RefreshCw,
                            self.i18n.t("plugin.refresh"),
                            catalog.request.is_some(),
                            cx.listener(|h, _, _, cx| h.refresh_plugin_catalog(cx)),
                        ))
                    })
                })
                .when(
                    market && catalog.entries.is_some() && catalog.failed,
                    |card| {
                        card.child(
                            div()
                                .text_color(rgb(self.tokens.ui.error))
                                .child(self.i18n.t("plugin.marketplace_load_error")),
                        )
                    },
                )
                .when(
                    market && catalog.entries.is_some() && catalog.request.is_some(),
                    |card| card.child(self.i18n.t("plugin.loading_marketplace")),
                )
                .into_any_element(),
            PluginSection::Content if market => {
                self.catalog_list(catalog.entries.as_deref().unwrap_or_default(), cx)
            }
            PluginSection::Content => {
                let has_background = self.window_wallpaper().is_some();
                ui.empty_installed(
                    ui.installed(div().into_any_element(), has_background),
                    false,
                    "plugin.browser_catalog_description",
                    has_background,
                )
            }
            _ => div().into_any_element(),
        }
    }

    fn filtered_plugins<'a>(&self, entries: &'a [Entry], cx: &App) -> Vec<&'a Entry> {
        let c = &self.pages.catalog;
        let search = self.plugin_search();
        let query = search.read(cx).text().trim().to_lowercase();
        entries
            .iter()
            .filter(|e| {
                catalog::entry_matches(e, &query)
                    && catalog::tag_matches(e.tags.as_deref().unwrap_or_default(), c.tag.as_deref())
            })
            .collect()
    }
    pub(crate) fn commit_catalog_page(
        &mut self,
        jump: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let catalog = &self.pages.catalog;
        let mut pager = catalog.pagination;
        pager.range(
            self.filtered_plugins(catalog.entries.as_deref().unwrap_or_default(), cx)
                .len(),
        );
        let text = self.plugin_page_field(jump).read(cx).text();
        if jump {
            let Some(page) = pager.jump_target(text) else {
                return;
            };
            pager.page = page;
        } else {
            let Some(size) = parse_plugin_page_size(text) else {
                return;
            };
            pager.set_page_size(size);
        }
        self.pages.catalog.pagination = pager;
        for jump in [false, true] {
            self.plugin_page_field(jump)
                .update(cx, |v, cx| v.sync_value("", cx));
        }
        w.focus(&self.focus, cx);
        cx.notify();
    }
    fn catalog_list(&self, entries: &[Entry], cx: &mut Context<Self>) -> AnyElement {
        let t = &self.tokens;
        let c = &self.pages.catalog;
        let search = self.plugin_search();
        let query = search.read(cx).text().trim().to_lowercase();
        let visible = self.filtered_plugins(entries, cx);
        let mut pager = c.pagination;
        let range = pager.range(visible.len());
        let page = pager.page;
        let pages = pager.page_count();
        let ui = self.plugin_page();
        let owner = cx.entity();
        let tags = ui.tags(
            catalog::filter_tags(
                entries
                    .iter()
                    .flat_map(|e| e.tags.iter().flatten().map(String::as_str)),
            ),
            &c.tag,
            move |tag, _, cx| {
                owner.update(cx, |h, cx| {
                    h.pages.catalog.tag = tag;
                    h.pages.catalog.pagination.page = 0;
                    h.plugin_page_field(true)
                        .update(cx, |v, cx| v.sync_value("", cx));
                    cx.notify();
                })
            },
        );
        let measured = std::rc::Rc::new(std::cell::Cell::new(None));
        let anchor = measured.clone();
        let trigger = select::select_trigger_with_focus_visible(
            t,
            ui.sort_label(c.sort),
            false,
            false,
            c.menu.is_some(),
        )
        .w(px(ui.sort_width()))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |h, _, _, cx| {
                if let Some(anchor) = anchor.get() {
                    let index = SORT_ORDERS
                        .iter()
                        .position(|&s| s == h.pages.catalog.sort)
                        .unwrap_or(0);
                    h.pages.catalog.menu = Some((anchor, index));
                    cx.notify();
                }
                cx.stop_propagation();
            }),
        );
        let owner = cx.weak_entity();
        let sort = select::select_anchor_probe(
            select::SelectAnchorId::PluginMarketplaceSort,
            trigger,
            move |a, _, cx| {
                measured.set(Some(a));
                let _ = owner.update(cx, |h, cx| {
                    if let Some((old, _)) = &mut h.pages.catalog.menu
                        && *old != a
                    {
                        *old = a;
                        cx.notify();
                    }
                });
            },
        )
        .into_any_element();
        let search = ui.icon_input(LucideIcon::Search, |padding| {
            select::select_inline_trigger_chrome(t, false, false, false)
                .cursor(CursorStyle::IBeam)
                .pl(px(padding))
                .child(search.clone())
                .into_any_element()
        });
        let has_background = self.window_wallpaper().is_some();
        let card = ui.marketplace(
            search.min_w(px(200.)).flex_1(),
            sort,
            tags,
            None,
            has_background,
        );
        if visible.is_empty() {
            let (icon, key, color) = if c.failed && entries.is_empty() {
                (
                    LucideIcon::ShieldAlert,
                    "plugin.marketplace_load_error",
                    t.ui.error,
                )
            } else if c.request.is_some() {
                (
                    LucideIcon::RefreshCw,
                    "plugin.loading_marketplace",
                    t.ui.text_muted,
                )
            } else if !query.is_empty() || c.tag.is_some() {
                (
                    LucideIcon::Search,
                    "plugin.no_search_results",
                    t.ui.text_muted,
                )
            } else {
                (
                    LucideIcon::Puzzle,
                    "plugin.marketplace_empty",
                    t.ui.text_muted,
                )
            };
            return ui.empty_marketplace(card, icon, self.i18n.t(key), color, has_background);
        }
        let jump_field = self.plugin_page_field(true);
        let size_field = self.plugin_page_field(false);
        jump_field.update(cx, |v, cx| v.environment(*t, (page + 1).to_string(), cx));
        size_field.update(cx, |v, cx| {
            v.environment(*t, pager.page_size.to_string(), cx)
        });
        let pagination = |footer: bool| {
            let jump = footer.then(|| {
                let text = jump_field.read(cx).text();
                ui.jump_input(
                    pages,
                    div()
                        .w(px(64.))
                        .child(jump_field.clone())
                        .into_any_element(),
                    !text.is_empty(),
                    !text.is_empty() && pager.jump_target(text).is_none(),
                    cx.listener(|h, _, w, cx| h.commit_catalog_page(true, w, cx)),
                )
            });
            let size = footer.then(|| {
                let text = size_field.read(cx).text();
                ui.size_input(
                    div()
                        .w(px(76.))
                        .child(size_field.clone())
                        .into_any_element(),
                    !text.is_empty(),
                    !text.is_empty() && parse_plugin_page_size(text).is_none(),
                    cx.listener(|h, _, w, cx| h.commit_catalog_page(false, w, cx)),
                )
            });
            let owner = cx.entity();
            ui.pagination(
                visible.len(),
                page,
                pages,
                pager.page_size,
                jump,
                size,
                move |index, _, cx| {
                    owner.update(cx, |h, cx| {
                        h.pages.catalog.pagination.page = index;
                        h.plugin_page_field(true)
                            .update(cx, |v, cx| v.sync_value("", cx));
                        cx.notify();
                    })
                },
            )
        };
        let rows = visible[range].iter().map(|entry| {
            let id = entry.id.clone();
            let expanded = c.expanded.contains(&id);
            let toggle = oxideterm_gpui_ui::button::icon_button_with_tooltip(
                t,
                if expanded {
                    LucideIcon::ChevronDown
                } else {
                    LucideIcon::ChevronRight
                }
                .path(),
                t.metrics.ui_menu_icon_size,
                rgb(t.ui.text_muted),
                oxideterm_gpui_ui::IconButtonOptions::compact(
                    oxideterm_gpui_settings_view::plugin_manager::PLUGIN_MANAGER_ROW_ACTION_SIZE,
                ),
                self.i18n.t(if expanded {
                    "plugin.hide_details"
                } else {
                    "plugin.show_details"
                }),
                "plugin-marketplace-details",
                false,
                cx.listener(move |h, _, _, cx| {
                    if !h.pages.catalog.expanded.remove(&id) {
                        h.pages.catalog.expanded.insert(id.clone());
                    }
                    cx.notify();
                }),
            );
            let element = ui.listing(
                Listing {
                    entry,
                    expanded,
                    installed_version: None,
                    update_available: false,
                    homepage: None,
                    license_url: None,
                    failed: false,
                    notice: None,
                    header_action: Some(toggle.into_any_element()),
                    actions: Vec::new(),
                },
                has_background,
            );
            (expanded, element)
        });
        ui.results(card, rows, pagination(true))
    }
}
