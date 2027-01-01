#!/usr/bin/env python3
"""Tests for the static GPUI UI quality audit script."""

from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "quality"))

import audit_ui


class AuditUiUnitTests(unittest.TestCase):
    def test_flags_oversized_backdrop_and_anchored_popup_w_full(self) -> None:
        source = """
fn render_menu(tokens: &ThemeTokens) -> Div {
    let popup = select_overlay_popup_with_max_height(tokens, 160.0, 248.0)
        .id("menu")
        .w_full();
    let backdrop = div()
        .w(px(10_000.0))
        .h(px(10_000.0));
    div().child(backdrop).child(popup)
}
"""
        findings = audit_ui.audit_source(
            Path("crates/connection/oxideterm-gpui-host-tools/src/view.rs"), source
        )
        rules = {f.rule for f in findings}
        self.assertIn("oversized-fake-backdrop", rules)
        self.assertIn("anchored-popup-w-full", rules)
        self.assertIn("popup-missing-occlude", rules)

    def test_clean_overlay_popup_and_modern_dialog_pass(self) -> None:
        source = """
fn render_clean(tokens: &ThemeTokens) -> Div {
    let divider = if tokens.is_modern_shell() {
        hairline_divider_color(tokens, false)
    } else {
        rgb(tokens.ui.border).into()
    };
    let popup = select_overlay_popup_with_max_height(tokens, 220.0, 248.0)
        .id("menu")
        .occlude()
        .on_mouse_down_out(|_, _, _| {});
    let dialog = dialog_content(tokens)
        .w(px(460.0))
        .max_w_full()
        .child(div().border_b_1().border_color(divider))
        .child(popup);
    dialog
}
"""
        findings = audit_ui.audit_source(
            Path("crates/connection/oxideterm-gpui-host-tools/src/dialogs/clean.rs"),
            source,
        )
        self.assertEqual(findings, [])

    def test_flags_dialog_fixed_width_and_raw_border_divider(self) -> None:
        source = """
fn render_dialog(tokens: &ThemeTokens) -> Div {
    dialog_content(tokens)
        .w(px(460.0))
        .child(
            div()
                .border_b_1()
                .border_color(rgb(tokens.ui.border))
                .child("Title"),
        )
}
"""
        findings = audit_ui.audit_source(
            Path("crates/connection/oxideterm-gpui-host-tools/src/dialogs/sudo.rs"),
            source,
        )
        rules = {f.rule for f in findings}
        self.assertIn("dialog-fixed-width-without-max-w-full", rules)
        self.assertIn("dialog-raw-border-divider", rules)

    def test_flags_rounded_overflow_hidden_without_clip_and_allows_clip_rounded(self) -> None:
        bad = """
fn card() -> Div {
    div().rounded(px(8.0)).overflow_hidden().child("hi")
}
"""
        good = """
fn card() -> Div {
    div().rounded(px(8.0)).overflow_hidden().clip_rounded().child("hi")
}
"""
        bad_rules = [
            f.rule
            for f in audit_ui.audit_source(
                Path("crates/ui/oxideterm-gpui-ui/src/card.rs"), bad
            )
        ]
        good_findings = audit_ui.audit_source(
            Path("crates/ui/oxideterm-gpui-ui/src/card.rs"), good
        )
        self.assertEqual(bad_rules, ["rounded-overflow-hidden-without-clip"])
        self.assertEqual(good_findings, [])

    def test_flags_gradient_wrapper_and_os_native_dialog(self) -> None:
        source = """
fn bad_shell(inner: Div) -> Div {
    let _ = rfd::MessageDialog::new();
    div()
        .p(px(1.5))
        .bg(linear_gradient(45.0, a, b))
        .child(inner)
}
"""
        findings = audit_ui.audit_source(
            Path("crates/ui/oxideterm-gpui-ui/src/ai/chat.rs"), source
        )
        rules = {f.rule for f in findings}
        self.assertIn("os-native-dialog-call", rules)
        self.assertIn("gradient-wrapper-over-child", rules)

    def test_ignores_inline_cfg_test_module_and_comments(self) -> None:
        source = """
// .w(px(10_000.0)) should not trigger in comments
fn ok() -> Div {
    div()
}

#[cfg(test)]
mod tests {
    fn helper() {
        let _ = div().w(px(10_000.0));
    }
}
"""
        findings = audit_ui.audit_source(
            Path("crates/ui/oxideterm-gpui-ui/src/example.rs"), source
        )
        self.assertEqual(findings, [])


if __name__ == "__main__":
    unittest.main()
