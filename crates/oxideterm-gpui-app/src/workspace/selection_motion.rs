use super::*;

pub(in crate::workspace) use oxideterm_gpui_cloud_sync::panel::CLOUD_SYNC_SWITCHER_ID;
pub(in crate::workspace) const PLUGIN_MANAGER_SWITCHER_ID: &str = "plugin-manager-tab-bar";
pub(in crate::workspace) const CONNECTION_RUNTIME_SWITCHER_ID: &str = "connection-runtime-tab-bar";

pub(in crate::workspace) const VERSION_MIGRATION_MOTION_SWITCHER_ID: &str =
    "version-migration-motion-switcher";

pub(super) use oxideterm_gpui_ui::motion::UserSegmentedControlMotionState;

impl WorkspaceApp {
    pub(in crate::workspace) fn begin_user_segmented_control_transition(
        &mut self,
        control_id: &'static str,
        target_index: usize,
        cx: &mut Context<Self>,
    ) {
        self.begin_user_segmented_control_transition_with_vertical_offset(
            control_id,
            target_index,
            None,
            cx,
        );
    }

    pub(in crate::workspace) fn begin_user_segmented_control_transition_from(
        &mut self,
        control_id: &'static str,
        previous_index: usize,
        target_index: usize,
        cx: &mut Context<Self>,
    ) {
        self.begin_user_segmented_control_transition_with_history(
            control_id,
            Some(previous_index),
            target_index,
            None,
            cx,
        );
    }

    pub(in crate::workspace) fn begin_user_segmented_control_transition_with_vertical_offset(
        &mut self,
        control_id: &'static str,
        target_index: usize,
        vertical_offset_y: Option<f32>,
        cx: &mut Context<Self>,
    ) {
        self.begin_user_segmented_control_transition_with_history(
            control_id,
            None,
            target_index,
            vertical_offset_y,
            cx,
        );
    }

    fn begin_user_segmented_control_transition_with_history(
        &mut self,
        control_id: &'static str,
        previous_index: Option<usize>,
        target_index: usize,
        vertical_offset_y: Option<f32>,
        cx: &mut Context<Self>,
    ) {
        let Some(motion) = oxideterm_gpui_ui::segmented_control_motion(&self.tokens) else {
            self.segmented_control_user_motion.clear(control_id);
            return;
        };
        let generation = if previous_index.is_some() {
            self.segmented_control_user_motion
                .begin_with_previous_index(
                    control_id,
                    previous_index,
                    target_index,
                    vertical_offset_y,
                )
        } else {
            self.segmented_control_user_motion
                .begin_with_vertical_offset(control_id, target_index, vertical_offset_y)
        };
        // User intent outlives a virtual-list row only for the real transition,
        // then expires so remounts and programmatic navigation render settled.
        cx.spawn(async move |weak, cx| {
            Timer::after(motion.duration).await;
            let _ = weak.update(cx, |this, cx| {
                if this
                    .segmented_control_user_motion
                    .finish(control_id, generation)
                {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(in crate::workspace) fn segmented_control_user_transition_active(
        &self,
        control_id: &'static str,
        active_index: usize,
    ) -> bool {
        self.segmented_control_user_motion
            .is_active_for(control_id, active_index)
    }

    pub(in crate::workspace) fn segmented_control_user_previous_index(
        &self,
        control_id: &'static str,
        active_index: usize,
    ) -> Option<usize> {
        self.segmented_control_user_motion
            .previous_index_for(control_id, active_index)
    }
}
