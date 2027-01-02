use crate::{RailElements, RailSide, SidebarSection};
use gpui::{AnyElement, App, Context, Div, Pixels, Point, Rgba, Stateful, Window, prelude::*};
use oxideterm_i18n::I18n;
use oxideterm_theme::ThemeTokens;
use std::rc::Rc;

pub enum ShellRequest {
    CustomizeToolbar(crate::toolbar_menu::Area, Point<Pixels>),
    ToolbarChoice(crate::toolbar_menu::Choice),
    ExitZen,
    HoverZenStrip(bool),
    HoverZenPill(bool),
    Toggle(RailSide),
    TogglePanel(RailSide),
    ToggleFloating,
    Pin(RailSide),
    DismissOverlay,
    Select(SidebarSection),
    BeginResize(RailSide),
    DragResize(Pixels),
    EndResize,
    ShowToggleHint(RailSide, String, Point<Pixels>),
    HideToggleHint(RailSide),
}

pub trait ShellHost: Sized + 'static {
    fn request(&mut self, request: ShellRequest, window: &mut Window, cx: &mut Context<Self>);
}

pub struct ShellEnvironment {
    pub swap_sidebars: bool,
    pub tab_leading_inset: f32,
    pub attention: [bool; 2],
    pub tokens: ThemeTokens,
    pub i18n: I18n,
    pub zen_mode: bool,
    pub titlebar_visible: bool,
    pub tabbar_visible: bool,
    pub chrome_locked: bool,
    pub chrome_background: Rgba,
    pub divider: Rgba,
    pub left_divider: Rgba,
}

/// The host supplies content and root event routing. Overlay children remain siblings
/// of the frame so absolute positioning and native hit testing use the window bounds.
pub struct ShellFrameSlots {
    pub environment: ShellEnvironment,
    pub root: Stateful<Div>,
    pub background: Option<AnyElement>,
    pub workbench_tint: Option<Rgba>,
    pub title_row: Option<AnyElement>,
    pub left_rail: Option<AnyElement>,
    pub left_panel: RailElements,
    pub tab_bar: Option<AnyElement>,
    pub tabs_in_titlebar: bool,
    /// True when the first visible titlebar tab is active and sits flush with
    /// the docked left sidebar edge so the workbench sheet merges seamlessly
    /// beneath it without a curved top-left corner gap.
    pub flush_active_leading_tab: bool,
    /// Optional paint-time lookup for the active titlebar tab's visible interior
    /// opening `(left, right)` in window coordinates (excluding the tab's own 1px
    /// left/right borders) so the Modern sheet's top 1px border opens cleanly beneath it.
    pub active_titlebar_tab_opening: Option<Rc<dyn Fn(&App) -> Option<(f32, f32)>>>,
    pub center: AnyElement,
    pub right_panel: RailElements,
    pub right_rail: Option<AnyElement>,
    pub overlays: crate::overlays::OverlayStack,
}

impl ShellFrameSlots {
    pub fn at(mut self, priority: u16) -> Self {
        self.overlays.at(priority);
        self
    }
}
impl FluentBuilder for ShellFrameSlots {}
impl ParentElement for ShellFrameSlots {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.overlays.extend(elements);
    }
}

pub enum ShellContent {
    Frame(ShellFrameSlots),
    /// An exclusive window surface, such as the desktop lock screen.
    Exclusive(AnyElement),
}

pub(crate) type FrameSource = dyn Fn(&mut Window, &mut App) -> ShellContent;
