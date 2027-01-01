use super::*;
use oxideterm_gpui_ui::confirm::{
    ConfirmDialogVariant, ConfirmDialogView, confirm_dialog_with_focus_motion,
};

impl SftpDialogView {
    pub(super) fn render_sftp_editor_close_confirm_dialog(
        &self,
        name: String,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let phase = self.sftp_view().read(cx).dialog_presence.phase();
        let dialog_visible = phase == oxideterm_gpui_ui::motion::ExitPhase::Visible;
        let dialog = confirm_dialog_with_focus_motion(
            &self.tokens,
            "sftp-editor-close-confirm",
            phase,
            ConfirmDialogView {
                variant: ConfirmDialogVariant::Default,
                title: self
                    .i18n
                    .t("sftp.preview.unsaved_changes_confirm")
                    .into_any_element(),
                description: None,
                cancel_label: self.i18n.t("sftp.dialogs.cancel").into_any_element(),
                confirm_label: self.i18n.t("sftp.preview.confirm").into_any_element(),
            },
            None,
            cx.listener(move |this, _event, window, cx| {
                // Tauri IDE/SFTP save-confirm dialogs close through
                // onOpenChange(false) -> cancel, never discard.
                this.restore_editor(name.clone(), window, cx);
                cx.stop_propagation();
                cx.notify();
            }),
            cx.listener(|this, _event, _window, cx| {
                this.close_editor(false, cx);
                cx.stop_propagation();
                cx.notify();
            }),
        );
        div()
            .absolute()
            .inset_0()
            .child(dialog)
            .when(!dialog_visible, |backdrop| {
                backdrop.child(
                    div()
                        .absolute()
                        .top_0()
                        .right_0()
                        .bottom_0()
                        .left_0()
                        .on_mouse_down(MouseButton::Left, |_event, _window, cx| {
                            cx.stop_propagation();
                        })
                        .on_mouse_down(MouseButton::Right, |_event, _window, cx| {
                            cx.stop_propagation();
                        })
                        .on_scroll(|_event, _window, cx| cx.stop_propagation()),
                )
            })
            .into_any_element()
    }
}
