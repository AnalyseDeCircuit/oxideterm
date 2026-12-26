use super::*;
use crate::appearance_page::CoreAppearancePage;
use crate::appearance_page::{APPEARANCE_BACKGROUND_SCOPE_SWITCHER_ID, BackgroundControls};
use oxideterm_settings::BackgroundScope;

pub(super) fn card(
    page: &CoreAppearancePage<'_>,
    owner: &Entity<PageState>,
    cx: &App,
) -> AnyElement {
    let state = owner.read(cx);
    let Some(sources) = state.wallpaper_gallery.as_ref() else {
        return div().into_any_element();
    };
    let terminal = &state.settings.terminal;
    let selected = WallpaperId::selected(terminal);
    let builtins = BundledWallpaper::ALL.into_iter().map(|b| WallpaperTile {
        id: WallpaperId::Bundled(b),
        name: b.filename().into(),
        format_key: if b == BundledWallpaper::Ambient {
            "settings_view.terminal.bg_format_png"
        } else {
            "settings_view.terminal.bg_format_webp"
        },
        thumbnail: (sources.source)(b),
    });
    let thumbnails = builtins
        .chain(state.wallpaper_tiles.iter().cloned())
        .map(|tile| {
            let id = tile.id;
            let active = Some(id) == selected;
            let pick = sources.request.clone();
            let remove = sources.request.clone();
            let color = rgb(page.tokens.ui.text_muted);
            crate::settings_background_thumbnail_frame(
                page.tokens,
                &tile.name,
                tile.thumbnail,
                active,
                page.i18n.t("settings_view.terminal.bg_active"),
                page.i18n.t(tile.format_key),
                move || super::nav::render_icon("lucide/image.svg", 20., color),
            )
            .id(gpui::SharedString::from(id.key()))
            .role(gpui::Role::Button)
            .aria_label(tile.name)
            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                pick(WallpaperAction::Select(id), cx);
                cx.stop_propagation();
            })
            .when(
                matches!(id, WallpaperId::Imported(_)) && !state.gallery_busy,
                |thumb| {
                    thumb.child(
                        crate::settings_background_thumbnail_remove_button(
                            page.tokens,
                            super::nav::render_icon("lucide/x.svg", 12., rgb(page.tokens.ui.text)),
                        )
                        .id((gpui::ElementId::from("remove-wallpaper"), id.key()))
                        .role(gpui::Role::Button)
                        .aria_label(page.i18n.t("settings_view.terminal.bg_clear"))
                        .on_mouse_down(
                            MouseButton::Left,
                            move |_, _, cx| {
                                remove(WallpaperAction::Remove(id), cx);
                                cx.stop_propagation();
                            },
                        ),
                    )
                },
            )
            .into_any_element()
        })
        .collect();
    let pick = sources.request.clone();
    let clear = sources.request.clone();
    let actions = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .child(
            page.appearance_action_button(
                "lucide/plus.svg",
                page.i18n.t("settings_view.terminal.bg_add"),
                move |_, _, cx| {
                    pick(WallpaperAction::Pick, cx);
                },
            )
            .when(state.gallery_busy, |b| b.opacity(0.5)),
        )
        .when(
            !state.wallpaper_tiles.is_empty() && !state.gallery_busy,
            |a| {
                a.child(
                    crate::settings_background_clear_all_button(
                        page.tokens,
                        page.i18n.t("settings_view.terminal.bg_clear_all"),
                        super::nav::render_icon(
                            "lucide/trash-2.svg",
                            14.,
                            rgb(page.tokens.ui.error),
                        ),
                    )
                    .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                        clear(WallpaperAction::Clear, cx);
                    }),
                )
            },
        );
    let count = BundledWallpaper::ALL.len() + state.wallpaper_tiles.len();
    let gallery = crate::settings_background_gallery(
        page.tokens,
        format!(
            "{} ({})",
            page.i18n.t("settings_view.terminal.bg_gallery"),
            count
        ),
        actions.into_any_element(),
        crate::settings_background_thumbnails_layout(thumbnails),
    );
    let error = state.gallery_error.map(|error| {
        let request = sources.request.clone();
        page.appearance_row(
            error,
            "",
            page.appearance_action_button(
                "lucide/refresh-cw.svg",
                page.i18n.t("ide.retry"),
                move |_, _, cx| request(WallpaperAction::Reload, cx),
            )
            .into_any_element(),
        )
    });
    let has_image = selected.is_some();
    let scope = has_image.then(|| {
        page.background_scope_control(
            terminal.background_scope,
            &state.navigation.motion,
            |scope, active, target| {
                let owner = owner.downgrade();
                move |_, _, cx| {
                    if target != active {
                        let _ = owner.update(cx, |s, cx| {
                            let tokens = s.tokens_cache;
                            s.animate_route(
                                APPEARANCE_BACKGROUND_SCOPE_SWITCHER_ID,
                                &tokens,
                                target,
                                None,
                                cx,
                            );
                            s.settings.terminal.background_scope = scope;
                            s.changed(cx);
                        });
                    }
                    cx.stop_propagation();
                }
            },
        )
    });
    let tabs = (has_image && terminal.background_scope == BackgroundScope::Content).then(|| {
        page.background_tabs(
            &terminal.background_enabled_tabs,
            sources.supports_tab,
            |pill, key, label| {
                let owner = owner.downgrade();
                pill.id((gpui::ElementId::from("browser-wallpaper-tab"), key))
                    .role(gpui::Role::Button)
                    .aria_label(state.i18n.t(label))
                    .on_click(move |_, _, cx| {
                        let _ = owner.update(cx, |s, cx| {
                            let tabs = &mut s.settings.terminal.background_enabled_tabs;
                            if let Some(i) = tabs.iter().position(|t| t == key) {
                                tabs.remove(i);
                            } else {
                                tabs.push(key.to_owned());
                            }
                            s.changed(cx);
                        });
                    })
                    .into_any_element()
            },
        )
    });
    let toggle = owner.downgrade();
    let rows = page.background_rows(
        terminal.background_enabled,
        terminal.background_opacity,
        BackgroundControls {
            preview: None,
            gallery,
            error,
            has_background: has_image,
            has_image,
            image_controls: vec![],
            scope,
            tabs,
        },
        move |_, _, cx| {
            let _ = toggle.update(cx, |s, cx| {
                s.settings.terminal.background_enabled = !s.settings.terminal.background_enabled;
                s.changed(cx);
            });
            cx.stop_propagation();
        },
        cx,
    );
    page.background_card(rows)
}
