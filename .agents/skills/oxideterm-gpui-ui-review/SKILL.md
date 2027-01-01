---
name: oxideterm-gpui-ui-review
description: Apply OxideTerm's GPUI UI authoring and PR review rules whenever creating, editing, or reviewing views, dialogs, popovers, dropdowns, animations, theme surfaces, or responsive layouts across oxideterm-gpui-* crates.
---

# OxideTerm GPUI UI Review

Use this skill **before** writing or modifying any GPUI interface in `crates/**/oxideterm-gpui-*`, and **during** PR review whenever a PR touches UI code.

## Core principles

- Reuse OxideTerm's existing GPUI primitives, surface tokens, modal shells, popover patterns, and motion helpers instead of hand-rolling local widgets.
- Every UI change must look and behave consistently across **Classic Shell + Modern Shell**, **Light + Dark themes**, **Wallpaper / Frosted Glass (`tab_surface`)**, and **narrow sidebar / small window widths**.
- Never use OS-native dialogs, menus, or controls (only OS file open/save pickers are allowed).

## Authoring rules and reference exemplars

### 1. Overlays, popovers, and dropdowns

- Build dropdown/popover menus with `oxideterm_gpui_ui::select::select_overlay_popup_with_max_height` (or `select_popup_with_max_height`), always adding `.occlude()`, `.track_scroll(&handle)`, and outside dismissal via `.on_mouse_down_out(...)` (or `oxideterm_gpui_ui::modal::popover_backdrop()` / `viewport_popover_backdrop(...)`).
- Animate popovers with `oxideterm_gpui_ui::motion::popover_zoom_enter(...)` and keep them on-screen with `anchored().snap_to_window_with_margin(px(8.0))`.
- **Never** hand-roll oversized transparent backdrops such as `.w(px(10_000.0)).h(px(10_000.0))` — they leak hover/scroll/right-click events and violate overlay conventions.
- **Never** chain `.w_full()` directly on a child of `anchored()` — `anchored()` has no fixed width, so `.w_full()` collapses to `min_w`. Pass an explicit clamped width derived from container/sidebar width.
- Always wire `Escape` dismissal for open menus (`key_handling.rs`) and modal focus/IME routing (`workspace/root/modal_owner.rs`, `workspace/ime/modal.rs`) for modal inputs.
- **Exemplars**:
  - `crates/connection/oxideterm-gpui-host-tools/src/entity/quick_monitor/menu.rs`
  - `crates/connection/oxideterm-gpui-host-tools/src/toolbar.rs`
  - `crates/connection/oxideterm-gpui-host-tools/src/entity/mux_user_view.rs`

### 2. Dialogs and modals

- Wrap modal shells in `oxideterm_gpui_ui::modal::dialog_content(tokens)` + `dismissible_dialog_backdrop()` (or `dialog_backdrop()`) + `dialog_enter(...)` + `overlay_content_boundary(...)`.
- Pair fixed dialog widths with `.max_w_full()` (e.g. `.w(px(460.0)).max_w_full()`) so narrow windows shrink cleanly instead of clipping.
- Use `oxideterm_gpui_ui::hairline_divider_color(tokens, false)` for header/footer dividers in Modern shell instead of raw `rgb(theme.border)`.
- Pass the dialog's keyboard focus state (`self.focus`) into footer action buttons and give async submissions clear busy feedback (disabled + loader icon/state).
- **Exemplars**:
  - `crates/connection/oxideterm-gpui-host-tools/src/health/tmux.rs` (`render_host_tmux_input_dialog_shell`)
  - `crates/connection/oxideterm-gpui-host-tools/src/dialogs/sudo.rs`

### 3. Surface tokens, Modern shell, wallpaper, and frosted glass

- Reuse `oxideterm_gpui_ui::surface` tokens (`control_soft_fill_color`, `control_soft_hover_color`, `control_border_color`, `control_hover_border_color`, `hairline_divider_color`, `modern_control_shadow`, `modern_pill_shadow`) instead of hardcoding `rgb(theme.bg_panel)` + `rgb(theme.border)`.
- **Wallpaper / `tab_surface` fill-leak rule**: Inside `tab_surface(...)`, solid palette backgrounds (`bg_card`, `bg_panel`, `bg_elevated`, etc.) are clamped translucent while `linear_gradient(...)` is not. Never simulate a gradient border or rim by filling an outer `div` with `linear_gradient(...)` and trying to cover its interior with a solid card fill — paint a hollow `PathBuilder::stroke(...)` via `window.paint_path(...)` instead.
- **Rounded clipping rule**: GPUI `.overflow_hidden()` clips to a sharp rectangle by default. Any rounded container using `.overflow_hidden()` (especially with tinted or hover-highlighted children) must pair `.clip_rounded()`.
- **Exemplars**:
  - `crates/ui/oxideterm-gpui-ui/src/ai/chat.rs` (`ai_chat_input_shell` hollow stroke rim)
  - `crates/ui/oxideterm-gpui-ui/src/surface.rs`

### 4. Hierarchy, responsive layout, and animation identity

- **Never nest clickable controls inside clickable controls** (e.g. an icon button inside a dropdown trigger). Place secondary actions as siblings next to the trigger.
- Avoid stacked double dividers (`border_b_1` on consecutive header strips) and avoid redundant secondary descriptions when the layout and labels already explain the control.
- **Cross-branch animation identity**: When multiple branches render the same animated component (such as `spring_tabs_list_fill`, `with_animation`, or `DisclosureMotions`), keep the **exact same ancestor `ElementId` path** across all branches; changing a parent `.id(...)` remounts the element and turns smooth sliding transitions into instant jumps.
  - **Exemplar**: `crates/connection/oxideterm-gpui-host-tools/src/health/tmux.rs` and `crates/connection/oxideterm-gpui-host-tools/src/multiplexer/panel.rs` both use `.id("host-mux-panel")` so Tmux ↔ Zellij ↔ Herdr tabs slide continuously.
- Every flex text node inside narrow sidebars, chips, or modal rows must set `.min_w_0()` + `.truncate()` (or wrap cleanly without horizontal overflow). Multi-line inputs/composers must have a `max_h` bound and internal scrollbar.

### 5. Interaction completeness, power discipline, and i18n

- Toggleable chips/selections must allow deselection (or clearly show mutual exclusion with sibling inputs).
- Tooltips must reflect live state (never show an "enter password" tooltip when credentials are already unlocked/cached).
- Animations must consume **0 frames when idle**, pause when `!window_active`, and degrade to static visuals when `!tokens.motion.enabled || !tokens.motion.spatial_enabled`.
- User-visible copy must live in `crates/foundation/oxideterm-i18n/locales/` across all 16 locales with zero hardcoded strings.

## PR UI Review Checklist (5-pass audit)

When reviewing a PR that touches UI code, inspect in this order:

1. **Structure & mount identity**: Check for cross-branch `ElementId` mismatches on animated controls, double dividers/bloated header stacking, and button-inside-button nesting.
2. **Overlays, events & keyboard**: Check popovers/dialogs for `.occlude()`, outside-dismiss (`on_mouse_down_out` / `popover_backdrop`), no `10_000px` fake backdrops, no `.w_full()` inside `anchored()`, `popover_zoom_enter`, `Escape` dismissal, and `modal_owner.rs` / `ime/modal.rs` registration.
3. **Dual-shell & wallpaper safety**: Verify `surface` tokens, Modern `hairline_divider_color`, `.clip_rounded()` on rounded `.overflow_hidden()` containers, `.max_w_full()` on dialogs, and zero `tab_surface` gradient-fill leaks.
4. **Interaction states & overflow**: Verify loading/submitting, empty, error, selected/deselected, live tooltips, narrow-sidebar truncation (`min_w_0()` + `truncate()`), and bounded scrolling.
5. **Automated checks**:
   - Run `python3 scripts/quality/audit_ui.py` (or `--base <base-ref>` for PR diffs) — zero compile, < 1s.
   - Run `python3 scripts/quality/audit_i18n.py` whenever locales or `i18n.t` calls changed.
