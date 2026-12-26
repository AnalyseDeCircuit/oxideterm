use crate::data::{ForwardRule, ForwardStats, ForwardUpdate, NodeId};
use crate::{ForwardInput, PortDetectionViewState};
use gpui::{App, MouseDownEvent, MouseMoveEvent, SharedString, Window};
use oxideterm_gpui_ui::text_input::{TextInputAnchor, TextInputAnchorId, TextInputViewport};
use oxideterm_i18n::I18n;
use oxideterm_theme::ThemeTokens;
use oxideterm_workspace::TabId;
use std::{collections::HashMap, ops::Range, rc::Rc, sync::Arc};

pub use oxideterm_workspace::forwarding::ForwardingQuickAction;
pub type ForwardingRuntimeOperation =
    oxideterm_workspace::forwarding::ForwardingRuntimeOperation<ForwardRule, ForwardUpdate>;
pub type ForwardingRuntimeSnapshot =
    oxideterm_workspace::forwarding::ForwardingRuntimeSnapshot<ForwardRule, ForwardStats>;

// A rendered frame can outlive the next stats tick. Updating counters must
// not copy the rules and tunnel names still held by that frame.
#[derive(Clone, Default, PartialEq)]
pub struct ForwardingViewSnapshot {
    pub rules: Arc<Vec<ForwardRule>>,
    pub names: Arc<HashMap<String, String>>,
    pub stats_by_forward_id: Arc<HashMap<String, ForwardStats>>,
}

impl From<ForwardingRuntimeSnapshot> for ForwardingViewSnapshot {
    fn from(snapshot: ForwardingRuntimeSnapshot) -> Self {
        Self {
            rules: Arc::new(snapshot.rules),
            names: Arc::new(snapshot.names),
            stats_by_forward_id: Arc::new(snapshot.stats_by_forward_id),
        }
    }
}

pub struct ForwardsFrame {
    pub tab_id: TabId,
    pub node_id: NodeId,
    pub node_ready: bool,
    pub can_save: bool,
    pub runtime: ForwardingViewSnapshot,
    pub ports: Arc<PortDetectionViewState>,
    pub tokens: ThemeTokens,
    pub i18n: I18n,
    pub has_background: bool,
    pub ui_font: SharedString,
    pub cjk_font: SharedString,
    pub mono_font: SharedString,
}

pub struct ForwardsImeFrame {
    pub anchor: TextInputAnchorId,
    pub viewport: TextInputViewport,
    pub active_offset: Option<usize>,
    pub selection: Option<Range<usize>>,
    pub composition: Option<String>,
    pub caret_visible: bool,
    pub place_anchor: Rc<dyn Fn(TextInputAnchor)>,
}

pub enum ForwardsRequest {
    SelectPage,
    FocusInput(ForwardInput, MouseDownEvent),
    DragInput(MouseMoveEvent),
    Refresh,
    ScanPorts,
    DismissPort(u16),
    Create {
        rule: ForwardRule,
        start: bool,
        check_health: bool,
    },
    Operation {
        operation: ForwardingRuntimeOperation,
        message_key: &'static str,
        sync_saved: bool,
    },
}

#[derive(Clone)]
pub struct ForwardsViewBindings {
    pub frame: Rc<dyn Fn(&App) -> Option<ForwardsFrame>>,
    pub ime: Rc<dyn Fn(ForwardInput, &App) -> Option<ForwardsImeFrame>>,
    pub dispatch: Rc<dyn Fn(ForwardsRequest, Option<&mut Window>, &mut App)>,
}
