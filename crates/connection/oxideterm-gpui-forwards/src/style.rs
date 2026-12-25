pub(crate) const FORWARDS_PAGE_PADDING: f32 = 16.0; // Tauri p-4
pub(crate) const FORWARDS_SECTION_GAP: f32 = 24.0; // Tauri space-y-6
pub(crate) const FORWARDS_TABLE_HEADER_H: f32 = 34.0; // Tauri px-4 py-2 text-sm
pub(crate) const FORWARDS_TABLE_ROW_H: f32 = 42.0;
pub(crate) const FORWARDS_TYPE_BADGE_H: f32 = 20.0;
pub(crate) const FORWARDS_BG_ACTIVE_THEME_ALPHA: u32 = 0x99; // Nested fills share the tab's sidebar-bounded tint budget.
pub(crate) const FORWARDS_BG_ACTIVE_HOVER_ALPHA: u32 = 0x80; // Tauri [data-bg-active] bg-hover 50%
pub(crate) const FORWARDS_BG_ACTIVE_SUNKEN_ALPHA: u32 = 0x59; // Tauri [data-bg-active] bg-sunken 35%
pub(crate) const FORWARDS_BG_ACTIVE_BORDER_ALPHA: u32 = 0xbf; // Tauri [data-bg-active] border 75%
pub(crate) const FORWARDS_BG_ACTIVE_BORDER_HALF_ALPHA: u32 = 0x60; // Tauri border/50 after active border mix
pub(crate) const FORWARDS_TW_ALPHA_05: u32 = 0x0d; // Tauri /5
pub(crate) const FORWARDS_TW_ALPHA_30: u32 = 0x4d; // Tauri /30
pub(crate) const FORWARDS_TW_ALPHA_40: u32 = 0x66; // Tauri /40
pub(crate) const FORWARDS_TW_ALPHA_50: u32 = 0x80; // Tauri /50
pub(crate) const FORWARDS_ALPHA_TRANSPARENT: u32 = 0x00; // Tauri transparent root when tab background is active
pub(crate) const FORWARDS_DEFAULT_BIND_ADDRESS: &str = "localhost"; // Tauri create form default bindAddress
pub(crate) const FORWARDS_DEFAULT_TARGET_HOST: &str = "localhost"; // Tauri create form default targetHost
// Neutral black literal used for modal backdrop scrims and transparent fill.
pub(crate) const TW_BLACK: u32 = 0x000000;

pub(crate) const FORWARDS_SECTION_LIST_INITIAL_ITEM_COUNT: usize = 5;
pub(crate) const FORWARDS_SECTION_LIST_ESTIMATED_HEIGHT: f32 = 180.0;
pub(crate) const FORWARDS_SECTION_LIST_OVERSCAN: usize = 2;
pub(crate) const FORWARDS_TABLE_ROW_LIST_INITIAL_ITEM_COUNT: usize = 0;
pub(crate) const FORWARDS_TABLE_ROW_LIST_ESTIMATED_HEIGHT: f32 = 42.0;
pub(crate) const FORWARDS_TABLE_ROW_LIST_OVERSCAN: usize = 8;
