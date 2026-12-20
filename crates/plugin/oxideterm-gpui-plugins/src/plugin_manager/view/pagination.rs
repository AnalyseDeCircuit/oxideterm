// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;

impl ManagerPanel {
    fn change_plugin_page(
        &self,
        tab: NativePluginManagerTab,
        page: usize,
        page_size: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        self.update_plugin_manager_state(cx, |manager| {
            manager.change_page(tab, page, page_size);
        });
        cx.notify();
    }

    pub(super) fn render_plugin_pagination(
        &self,
        tab: NativePluginManagerTab,
        total: usize,
        is_footer: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let pagination =
            self.plugin_manager_state(cx).pagination[native_plugin_manager_tab_index(tab)];
        let page = pagination.page;
        let page_count = pagination.page_count();
        let jump = is_footer.then(|| {
            let jump_input = match tab {
                NativePluginManagerTab::Installed => SettingsInput::NativePluginInstalledPageJump,
                NativePluginManagerTab::Marketplace => {
                    SettingsInput::NativePluginMarketplacePageJump
                }
            };
            let draft = self.host.page_draft(jump_input, cx);
            let jump_focused = draft.is_some();
            let jump_invalid = draft.is_some_and(|value| pagination.jump_target(value).is_none());
            self.plugin_page().jump_input(
                page_count,
                self.host.control(
                    ManagerControl::Number(jump_input, (page + 1).to_string(), 64.0),
                    cx,
                ),
                jump_focused,
                jump_invalid,
                cx.listener(|this, _, _, cx| this.host.dispatch(ManagerRequest::CommitJump, cx)),
            )
        });
        let size = is_footer.then(|| {
            let input = match tab {
                NativePluginManagerTab::Installed => SettingsInput::NativePluginInstalledPageSize,
                NativePluginManagerTab::Marketplace => {
                    SettingsInput::NativePluginMarketplacePageSize
                }
            };
            let draft = self.host.page_draft(input, cx);
            let focused = draft.is_some();
            let invalid = draft.is_some_and(|value| parse_plugin_page_size(value).is_none());
            self.plugin_page().size_input(
                self.host.control(
                    ManagerControl::Number(input, pagination.page_size.to_string(), 76.0),
                    cx,
                ),
                focused,
                invalid,
                cx.listener(|this, _, _, cx| this.host.dispatch(ManagerRequest::CommitSize, cx)),
            )
        });
        let owner = cx.entity();
        self.plugin_page().pagination(
            total,
            page,
            page_count,
            pagination.page_size,
            jump,
            size,
            move |index, _, cx| {
                owner.update(cx, |this, cx| this.change_plugin_page(tab, index, None, cx))
            },
        )
    }
}
