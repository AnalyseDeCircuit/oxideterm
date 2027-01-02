use super::{CoreSelectMenu, CoreSelectOwner, SelectMenuRequest};
use crate::{SettingsInput, SettingsSelect, font_family_label, terminal_cjk_font_label};
use gpui::{AnyElement, App, Context, Entity, MouseButton, SharedString, div, prelude::*, px, rgb};
use oxideterm_gpui_editor::line_edit::{FieldEvent, LineField};
use oxideterm_gpui_ui::{
    Scrollable,
    select::{
        select_label, select_option, select_option_action,
        select_panel_overlay_popup_with_max_height, select_separator,
    },
};
use oxideterm_settings::{FontFamily, JETBRAINS_MONO_SUBSET_FAMILY, MAPLE_MONO_SUBSET_FAMILY};
use oxideterm_theme::ThemeTokens;
use std::collections::HashSet;
use std::sync::{Arc, OnceLock};

const FONT_POPUP_MIN_WIDTH: f32 = 272.0;
const FONT_POPUP_MAX_HEIGHT: f32 = 340.0;
const FONT_SEARCH_MAX_RESULTS: usize = 50;

const BUNDLED_FONT_FAMILIES: &[(FontFamily, &str)] = &[
    (FontFamily::Jetbrains, JETBRAINS_MONO_SUBSET_FAMILY),
    (FontFamily::Maple, MAPLE_MONO_SUBSET_FAMILY),
];

const KNOWN_CODING_FONT_KEYWORDS: &[&str] = &[
    "mono",
    "code",
    "console",
    "terminal",
    "nerd",
    "fixed",
    "cascadia",
    "consolas",
    "menlo",
    "monaco",
    "iosevka",
    "hack",
    "inconsolata",
    "sarasa",
    "courier",
    "cousine",
    "fantasque",
    "hermit",
    "agave",
    "lilex",
    "0xproto",
    "maple",
    "meslo",
    "jetbrains",
    "fira",
    "source code",
    "ibm plex",
    "victor",
    "geist",
    "recursive",
    "juliamono",
    "monolisa",
    "operator",
    "dank",
    "andale",
    "anonymous pro",
];

const KNOWN_CJK_FONT_KEYWORDS: &[&str] = &[
    "cjk",
    "pingfang",
    "hiragino",
    "heiti",
    "songti",
    "kaiti",
    "yahei",
    "simhei",
    "simsun",
    "nsimsun",
    "dengxian",
    "sarasa",
    "source han",
    "lxgw",
    "wenquanyi",
    "malgun",
    "gothic",
    "meiryo",
    "mincho",
    "biz ud",
    "noto sans sc",
    "noto sans tc",
    "noto sans jp",
    "noto sans kr",
    "noto serif sc",
    "noto serif tc",
    "noto serif jp",
    "noto serif kr",
    " sc",
    " tc",
    " jp",
    " kr",
    " cn",
];

const KNOWN_UI_FONT_KEYWORDS: &[&str] = &[
    "sf pro",
    "pingfang",
    "hiragino",
    "helvetica",
    "inter",
    "segoe ui",
    "yahei",
    "misans",
    "harmonyos",
    "noto sans",
    "source han sans",
    "ibm plex sans",
    "roboto",
    "ubuntu",
    "cantarell",
    "dejavu sans",
    "liberation sans",
    "sarasa",
    "lxgw",
    "geist",
    "plus jakarta",
    "dm sans",
    "lato",
    "open sans",
    "arial",
    "verdana",
    "tahoma",
    "apple sd gothic",
    "malgun",
    "meiryo",
    "yu gothic",
    "yugothic",
    "biz ud",
    "pretendard",
    "spoqa",
];

fn is_recommended_ui_font(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    KNOWN_UI_FONT_KEYWORDS.iter().any(|kw| lower.contains(kw))
}

pub(crate) fn ui_font_is_custom(family: &str, cx: &App) -> bool {
    let trimmed = family.trim();
    if trimmed.is_empty() {
        return false;
    }
    if trimmed.contains(',') {
        return true;
    }
    !cached_system_fonts(cx)
        .iter()
        .any(|name| name.eq_ignore_ascii_case(trimmed))
}

static CACHED_SYSTEM_FONTS: OnceLock<Arc<Vec<String>>> = OnceLock::new();

pub(crate) fn cached_system_fonts(cx: &App) -> Arc<Vec<String>> {
    CACHED_SYSTEM_FONTS
        .get_or_init(|| {
            let bundled: HashSet<String> = [JETBRAINS_MONO_SUBSET_FAMILY, MAPLE_MONO_SUBSET_FAMILY]
                .into_iter()
                .map(str::to_ascii_lowercase)
                .collect();

            let mut seen = HashSet::new();
            let mut names = Vec::new();
            for raw in cx.text_system().all_font_names() {
                let trimmed = raw.trim();
                if trimmed.is_empty() || trimmed.starts_with('.') {
                    continue;
                }
                let lower = trimmed.to_ascii_lowercase();
                if bundled.contains(&lower) || !seen.insert(lower) {
                    continue;
                }
                names.push(trimmed.to_owned());
            }
            names.sort_by_key(|name| name.to_ascii_lowercase());
            Arc::new(names)
        })
        .clone()
}

fn is_coding_or_mono_font(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    KNOWN_CODING_FONT_KEYWORDS
        .iter()
        .any(|kw| lower.contains(kw))
}

fn is_cjk_font(name: &str) -> bool {
    if !name.is_ascii() {
        return true;
    }
    let lower = name.to_ascii_lowercase();
    KNOWN_CJK_FONT_KEYWORDS.iter().any(|kw| lower.contains(kw))
}

fn system_font_to_enum(name: &str) -> Option<FontFamily> {
    if name.eq_ignore_ascii_case("Cascadia Code") {
        Some(FontFamily::Cascadia)
    } else if name.eq_ignore_ascii_case("Consolas") {
        Some(FontFamily::Consolas)
    } else if name.eq_ignore_ascii_case("Menlo") {
        Some(FontFamily::Menlo)
    } else {
        None
    }
}

pub struct FontSearchState {
    field: Entity<LineField>,
    tokens: ThemeTokens,
    _sub: gpui::Subscription,
}

impl FontSearchState {
    pub fn new<S: 'static>(tokens: ThemeTokens, placeholder: String, cx: &mut Context<S>) -> Self {
        let field = cx.new(|cx| LineField::new(tokens, placeholder, false, cx));
        let sub = cx.subscribe(&field, |_, _, event: &FieldEvent, cx| {
            if matches!(event, FieldEvent::Changed) {
                cx.notify();
            }
        });
        Self {
            field,
            tokens,
            _sub: sub,
        }
    }

    pub fn field(&self) -> Entity<LineField> {
        self.field.clone()
    }

    pub fn sync_environment(&mut self, tokens: ThemeTokens, placeholder: String, cx: &mut App) {
        self.tokens = tokens;
        self.field
            .update(cx, |f, cx| f.environment(tokens, placeholder, cx));
    }

    pub fn clear(&self, cx: &mut App) {
        self.field.update(cx, |f, cx| f.sync_value("", cx));
    }
}

impl<S: CoreSelectOwner> CoreSelectMenu<'_, S> {
    fn font_search_header(&self, cx: &App) -> (AnyElement, String) {
        let field = self.owner.read(cx).font_search_field();
        let query = field.read(cx).text().trim().to_ascii_lowercase();
        let header = div()
            .w_full()
            .px(px(6.0))
            .pt(px(4.0))
            .pb(px(6.0))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(field)
            .into_any_element();
        (header, query)
    }

    pub(super) fn render_font_family_menu(
        &self,
        _select: SettingsSelect,
        ide: bool,
        width: f32,
        cx: &App,
    ) -> Scrollable<gpui::Div> {
        let popup_width = width.max(FONT_POPUP_MIN_WIDTH);
        let (search_header, query) = self.font_search_header(cx);
        let system_fonts = cached_system_fonts(cx);
        let mut popup = select_panel_overlay_popup_with_max_height(
            self.tokens,
            popup_width,
            FONT_POPUP_MAX_HEIGHT,
        )
        .occlude()
        .child(search_header)
        .child(select_separator(self.tokens));

        let current_enum = if ide {
            self.settings.ide.font_family
        } else {
            Some(self.settings.terminal.font_family)
        };
        let current_custom = if ide {
            self.settings.ide.custom_font_family.trim()
        } else {
            self.settings.terminal.custom_font_family.trim()
        };

        if ide && query.is_empty() {
            let clear_owner = self.owner.clone();
            popup = popup.child(select_option_action(
                select_option(
                    self.tokens,
                    self.i18n.t("settings_view.ide.follow_terminal"),
                    current_enum.is_none(),
                ),
                false,
                false,
                self.action(move |this, _event, window, cx| {
                    clear_owner.update(cx, |owner, cx| owner.clear_font_search(cx));
                    this.send(SelectMenuRequest::Close, window, cx);
                    this.send(
                        SelectMenuRequest::Edit(Box::new(|settings| {
                            settings.ide.font_family = None;
                        })),
                        window,
                        cx,
                    );
                    cx.stop_propagation();
                }),
            ));
        }

        // Section 1: Bundled (Subset) fonts.
        let matching_bundled: Vec<(FontFamily, &str, String)> = BUNDLED_FONT_FAMILIES
            .iter()
            .filter_map(|&(family, preview_font)| {
                let label = font_family_label(family, self.i18n);
                if query.is_empty() || label.to_ascii_lowercase().contains(&query) {
                    Some((family, preview_font, label))
                } else {
                    None
                }
            })
            .collect();

        if !matching_bundled.is_empty() {
            popup = popup.child(select_label(
                self.tokens,
                self.i18n.t("settings_view.terminal.font_group_builtin"),
            ));
            for (family, preview_font, label) in matching_bundled {
                let selected = current_enum == Some(family);
                let clear_owner = self.owner.clone();
                popup = popup.child(select_option_action(
                    select_option(self.tokens, label, selected).font_family(preview_font),
                    false,
                    false,
                    self.action(move |this, _event, window, cx| {
                        clear_owner.update(cx, |owner, cx| owner.clear_font_search(cx));
                        this.send(SelectMenuRequest::Close, window, cx);
                        this.send(
                            SelectMenuRequest::Edit(Box::new(move |settings| {
                                if ide {
                                    settings.ide.font_family = Some(family);
                                } else {
                                    settings.terminal.font_family = family;
                                }
                            })),
                            window,
                            cx,
                        );
                        cx.stop_propagation();
                    }),
                ));
            }
        }

        // Section 2: Installed system fonts (coding/monospace by default, all installed when searching).
        let matching_system: Vec<&String> = if query.is_empty() {
            system_fonts
                .iter()
                .filter(|name| is_coding_or_mono_font(name))
                .collect()
        } else {
            system_fonts
                .iter()
                .filter(|name| name.to_ascii_lowercase().contains(&query))
                .take(FONT_SEARCH_MAX_RESULTS)
                .collect()
        };

        if !matching_system.is_empty() {
            popup = popup.child(select_label(
                self.tokens,
                self.i18n.t("settings_view.terminal.font_group_system"),
            ));
            for name in matching_system {
                let mapped_enum = system_font_to_enum(name);
                let selected = match mapped_enum {
                    Some(enum_val) => current_enum == Some(enum_val),
                    None => {
                        current_enum == Some(FontFamily::Custom)
                            && current_custom.eq_ignore_ascii_case(name)
                    }
                };
                let picked_name = name.clone();
                let preview_family = SharedString::from(name.clone());
                let clear_owner = self.owner.clone();
                popup = popup.child(select_option_action(
                    select_option(self.tokens, name.clone(), selected).font_family(preview_family),
                    false,
                    false,
                    self.action(move |this, _event, window, cx| {
                        let picked = picked_name.clone();
                        clear_owner.update(cx, |owner, cx| owner.clear_font_search(cx));
                        this.send(SelectMenuRequest::Close, window, cx);
                        this.send(
                            SelectMenuRequest::Edit(Box::new(move |settings| {
                                if let Some(enum_val) = mapped_enum {
                                    if ide {
                                        settings.ide.font_family = Some(enum_val);
                                    } else {
                                        settings.terminal.font_family = enum_val;
                                    }
                                } else if ide {
                                    settings.ide.font_family = Some(FontFamily::Custom);
                                    settings.ide.custom_font_family = picked;
                                } else {
                                    settings.terminal.font_family = FontFamily::Custom;
                                    settings.terminal.custom_font_family = picked;
                                }
                            })),
                            window,
                            cx,
                        );
                        cx.stop_propagation();
                    }),
                ));
            }
        } else if !query.is_empty() {
            popup = popup.child(
                div()
                    .w_full()
                    .px(px(10.0))
                    .py(px(8.0))
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .text_color(rgb(self.tokens.ui.text_muted))
                    .child(self.i18n.t("settings_view.terminal.font_no_matches")),
            );
        }

        // Footer: Custom font stack entry (always available for multi-font stacks).
        let is_unmatched_custom = current_enum == Some(FontFamily::Custom)
            && (current_custom.is_empty()
                || !system_fonts
                    .iter()
                    .any(|n| n.eq_ignore_ascii_case(current_custom)));
        let clear_owner = self.owner.clone();
        popup = popup
            .child(select_separator(self.tokens))
            .child(select_option_action(
                select_option(
                    self.tokens,
                    font_family_label(FontFamily::Custom, self.i18n),
                    is_unmatched_custom,
                ),
                false,
                false,
                self.action(move |this, _event, window, cx| {
                    clear_owner.update(cx, |owner, cx| owner.clear_font_search(cx));
                    this.send(SelectMenuRequest::Close, window, cx);
                    this.send(
                        SelectMenuRequest::Edit(Box::new(move |settings| {
                            if ide {
                                settings.ide.font_family = Some(FontFamily::Custom);
                            } else {
                                settings.terminal.font_family = FontFamily::Custom;
                            }
                        })),
                        window,
                        cx,
                    );
                    this.send(
                        SelectMenuRequest::Focus(if ide {
                            SettingsInput::IdeCustomFontFamily
                        } else {
                            SettingsInput::TerminalCustomFontFamily
                        }),
                        window,
                        cx,
                    );
                    cx.stop_propagation();
                }),
            ));

        popup
    }

    pub(super) fn render_cjk_font_menu(
        &self,
        _select: SettingsSelect,
        ide: bool,
        width: f32,
        cx: &App,
    ) -> Scrollable<gpui::Div> {
        let popup_width = width.max(FONT_POPUP_MIN_WIDTH);
        let (search_header, query) = self.font_search_header(cx);
        let system_fonts = cached_system_fonts(cx);
        let mut popup = select_panel_overlay_popup_with_max_height(
            self.tokens,
            popup_width,
            FONT_POPUP_MAX_HEIGHT,
        )
        .occlude()
        .child(search_header)
        .child(select_separator(self.tokens));

        let current_family = if ide {
            self.settings.ide.cjk_font_family.as_deref().map(str::trim)
        } else {
            Some(self.settings.terminal.cjk_font_family.trim())
        };
        let custom_flag = self.owner.read(cx).custom_cjk(ide);

        if query.is_empty() {
            if ide {
                let clear_owner = self.owner.clone();
                popup = popup.child(select_option_action(
                    select_option(
                        self.tokens,
                        self.i18n.t("settings_view.ide.follow_terminal"),
                        !custom_flag && current_family.is_none(),
                    ),
                    false,
                    false,
                    self.action(move |this, _event, window, cx| {
                        clear_owner.update(cx, |owner, cx| {
                            owner.clear_font_search(cx);
                            owner.set_custom_cjk(true, false);
                        });
                        this.send(SelectMenuRequest::Close, window, cx);
                        this.send(
                            SelectMenuRequest::Edit(Box::new(|settings| {
                                settings.ide.cjk_font_family = None;
                            })),
                            window,
                            cx,
                        );
                        cx.stop_propagation();
                    }),
                ));
            }
            let clear_owner = self.owner.clone();
            popup = popup.child(select_option_action(
                select_option(
                    self.tokens,
                    self.i18n.t("settings_view.terminal.cjk_font_auto"),
                    !custom_flag && current_family == Some(""),
                ),
                false,
                false,
                self.action(move |this, _event, window, cx| {
                    clear_owner.update(cx, |owner, cx| {
                        owner.clear_font_search(cx);
                        owner.set_custom_cjk(ide, false);
                    });
                    this.send(SelectMenuRequest::Close, window, cx);
                    this.send(
                        SelectMenuRequest::Edit(Box::new(move |settings| {
                            if ide {
                                settings.ide.cjk_font_family = Some(String::new());
                            } else {
                                settings.terminal.cjk_font_family.clear();
                            }
                        })),
                        window,
                        cx,
                    );
                    cx.stop_propagation();
                }),
            ));
        }

        // Bundled Maple Mono NF CN (Subset)
        let maple_label = terminal_cjk_font_label(MAPLE_MONO_SUBSET_FAMILY, self.i18n);
        if query.is_empty() || maple_label.to_ascii_lowercase().contains(&query) {
            let clear_owner = self.owner.clone();
            popup = popup
                .child(select_label(
                    self.tokens,
                    self.i18n.t("settings_view.terminal.font_group_builtin"),
                ))
                .child(select_option_action(
                    select_option(
                        self.tokens,
                        maple_label,
                        !custom_flag && current_family == Some(MAPLE_MONO_SUBSET_FAMILY),
                    )
                    .font_family(MAPLE_MONO_SUBSET_FAMILY),
                    false,
                    false,
                    self.action(move |this, _event, window, cx| {
                        clear_owner.update(cx, |owner, cx| {
                            owner.clear_font_search(cx);
                            owner.set_custom_cjk(ide, false);
                        });
                        this.send(SelectMenuRequest::Close, window, cx);
                        this.send(
                            SelectMenuRequest::Edit(Box::new(move |settings| {
                                if ide {
                                    settings.ide.cjk_font_family =
                                        Some(MAPLE_MONO_SUBSET_FAMILY.to_string());
                                } else {
                                    settings.terminal.cjk_font_family =
                                        MAPLE_MONO_SUBSET_FAMILY.to_string();
                                }
                            })),
                            window,
                            cx,
                        );
                        cx.stop_propagation();
                    }),
                ));
        }

        // Installed system CJK fonts (or all installed fonts when searching)
        let matching_system: Vec<&String> = if query.is_empty() {
            system_fonts
                .iter()
                .filter(|name| is_cjk_font(name))
                .collect()
        } else {
            system_fonts
                .iter()
                .filter(|name| name.to_ascii_lowercase().contains(&query))
                .take(FONT_SEARCH_MAX_RESULTS)
                .collect()
        };

        if !matching_system.is_empty() {
            popup = popup.child(select_label(
                self.tokens,
                self.i18n.t("settings_view.terminal.font_group_system"),
            ));
            for name in matching_system {
                let selected = !custom_flag
                    && current_family.is_some_and(|cur| cur.eq_ignore_ascii_case(name));
                let picked_name = name.clone();
                let preview_family = SharedString::from(name.clone());
                let clear_owner = self.owner.clone();
                popup = popup.child(select_option_action(
                    select_option(self.tokens, name.clone(), selected).font_family(preview_family),
                    false,
                    false,
                    self.action(move |this, _event, window, cx| {
                        let picked = picked_name.clone();
                        clear_owner.update(cx, |owner, cx| {
                            owner.clear_font_search(cx);
                            owner.set_custom_cjk(ide, false);
                        });
                        this.send(SelectMenuRequest::Close, window, cx);
                        this.send(
                            SelectMenuRequest::Edit(Box::new(move |settings| {
                                if ide {
                                    settings.ide.cjk_font_family = Some(picked);
                                } else {
                                    settings.terminal.cjk_font_family = picked;
                                }
                            })),
                            window,
                            cx,
                        );
                        cx.stop_propagation();
                    }),
                ));
            }
        } else if !query.is_empty() {
            popup = popup.child(
                div()
                    .w_full()
                    .px(px(10.0))
                    .py(px(8.0))
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .text_color(rgb(self.tokens.ui.text_muted))
                    .child(self.i18n.t("settings_view.terminal.font_no_matches")),
            );
        }

        let clear_owner = self.owner.clone();
        popup = popup
            .child(select_separator(self.tokens))
            .child(select_option_action(
                select_option(
                    self.tokens,
                    self.i18n.t("settings_view.terminal.cjk_font_custom"),
                    custom_flag,
                ),
                false,
                false,
                self.action(move |this, _, window, cx| {
                    clear_owner.update(cx, |owner, cx| {
                        owner.clear_font_search(cx);
                        owner.set_custom_cjk(ide, true);
                    });
                    this.send(
                        SelectMenuRequest::Focus(if ide {
                            SettingsInput::IdeCjkFontFamily
                        } else {
                            SettingsInput::TerminalCjkFontFamily
                        }),
                        window,
                        cx,
                    );
                    cx.stop_propagation();
                }),
            ));

        popup
    }

    pub(super) fn render_ui_font_menu(&self, width: f32, cx: &App) -> Scrollable<gpui::Div> {
        let popup_width = width.max(FONT_POPUP_MIN_WIDTH);
        let (search_header, query) = self.font_search_header(cx);
        let system_fonts = cached_system_fonts(cx);
        let mut popup = select_panel_overlay_popup_with_max_height(
            self.tokens,
            popup_width,
            FONT_POPUP_MAX_HEIGHT,
        )
        .occlude()
        .child(search_header)
        .child(select_separator(self.tokens));

        let current_family = self.settings.appearance.ui_font_family.trim();
        let custom_flag =
            self.owner.read(cx).custom_ui_font() || ui_font_is_custom(current_family, cx);

        if query.is_empty() {
            let clear_owner = self.owner.clone();
            popup = popup.child(select_option_action(
                select_option(
                    self.tokens,
                    self.i18n.t("settings_view.appearance.ui_font_placeholder"),
                    !custom_flag && current_family.is_empty(),
                ),
                false,
                false,
                self.action(move |this, _event, window, cx| {
                    clear_owner.update(cx, |owner, cx| {
                        owner.clear_font_search(cx);
                        owner.set_custom_ui_font(false);
                    });
                    this.send(SelectMenuRequest::Close, window, cx);
                    this.send(
                        SelectMenuRequest::Edit(Box::new(|settings| {
                            settings.appearance.ui_font_family.clear();
                        })),
                        window,
                        cx,
                    );
                    cx.stop_propagation();
                }),
            ));
        }

        let matching_system: Vec<&String> = if query.is_empty() {
            let recommended: Vec<&String> = system_fonts
                .iter()
                .filter(|name| {
                    is_recommended_ui_font(name)
                        || (!current_family.is_empty() && name.eq_ignore_ascii_case(current_family))
                })
                .collect();
            if recommended.is_empty() {
                system_fonts.iter().take(FONT_SEARCH_MAX_RESULTS).collect()
            } else {
                recommended
            }
        } else {
            system_fonts
                .iter()
                .filter(|name| name.to_ascii_lowercase().contains(&query))
                .take(FONT_SEARCH_MAX_RESULTS)
                .collect()
        };

        if !matching_system.is_empty() {
            popup = popup.child(select_label(
                self.tokens,
                self.i18n.t("settings_view.terminal.font_group_system"),
            ));
            for name in matching_system {
                let selected = !custom_flag && current_family.eq_ignore_ascii_case(name);
                let picked_name = name.clone();
                let preview_family = SharedString::from(name.clone());
                let clear_owner = self.owner.clone();
                popup = popup.child(select_option_action(
                    select_option(self.tokens, name.clone(), selected).font_family(preview_family),
                    false,
                    false,
                    self.action(move |this, _event, window, cx| {
                        let picked = picked_name.clone();
                        clear_owner.update(cx, |owner, cx| {
                            owner.clear_font_search(cx);
                            owner.set_custom_ui_font(false);
                        });
                        this.send(SelectMenuRequest::Close, window, cx);
                        this.send(
                            SelectMenuRequest::Edit(Box::new(move |settings| {
                                settings.appearance.ui_font_family = picked;
                            })),
                            window,
                            cx,
                        );
                        cx.stop_propagation();
                    }),
                ));
            }
        } else if !query.is_empty() {
            popup = popup.child(
                div()
                    .w_full()
                    .px(px(10.0))
                    .py(px(8.0))
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .text_color(rgb(self.tokens.ui.text_muted))
                    .child(self.i18n.t("settings_view.terminal.font_no_matches")),
            );
        }

        let clear_owner = self.owner.clone();
        popup = popup
            .child(select_separator(self.tokens))
            .child(select_option_action(
                select_option(
                    self.tokens,
                    self.i18n.t("settings_view.terminal.font_custom"),
                    custom_flag,
                ),
                false,
                false,
                self.action(move |this, _, window, cx| {
                    clear_owner.update(cx, |owner, cx| {
                        owner.clear_font_search(cx);
                        owner.set_custom_ui_font(true);
                    });
                    this.send(
                        SelectMenuRequest::Focus(SettingsInput::AppearanceUiFont),
                        window,
                        cx,
                    );
                    cx.stop_propagation();
                }),
            ));

        popup
    }
}
