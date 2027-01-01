impl IdeSurface {
    fn render_modal_overlay(&self, dialog: impl IntoElement) -> AnyElement {
        dialog_backdrop().child(dialog).into_any_element()
    }

    fn ide_bg(&self, color: u32, fallback_alpha: u32) -> gpui::Rgba {
        if self.runtime_settings.background_active {
            // The enclosing `tab_canvas_surface` already owns the uniform
            // wallpaper/glass tint; stacking a fixed alpha coat here double-tints
            // the tree, tab strip, and status bar relative to the editor canvas.
            rgba(0x00000000)
        } else {
            rgba((color << 8) | fallback_alpha)
        }
    }

    fn ide_editor_content_bg(&self, color: u32) -> gpui::Rgba {
        if self.runtime_settings.background_active {
            // Tauri IDE leaves CodeMirror's scroller transparent when the tab
            // background is active; the tab strip/status/tree keep the 40% tint.
            rgba(color << 8)
        } else {
            rgb(color)
        }
    }

    fn icon(&self, path: &'static str, size: f32, color: u32) -> AnyElement {
        svg()
            .path(path)
            .size(px(size))
            .text_color(rgb(color))
            .into_any_element()
    }

    fn spinner_icon(&self, id: impl Into<gpui::ElementId>, size: f32, color: u32) -> AnyElement {
        // The shared motion helper applies the active Off, Reduced, or full-motion profile.
        oxideterm_gpui_ui::motion::animated_spinner(
            &self.tokens,
            id,
            svg()
                .path("lucide/loader-circle.svg")
                .size(px(size))
                .text_color(rgb(color)),
        )
    }
}
