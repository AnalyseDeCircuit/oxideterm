use super::*;
use crate::form_entity::ConnectionSelectAnchorStore;

/// The desktop flow retains ownership of its draft; a portable mount needs only form state.
#[derive(Clone)]
pub(in crate::views) enum FormOwner {
    #[cfg(not(target_family = "wasm"))]
    Desktop(Entity<ConnectionFlowEntity>),
    Portable(Entity<ConnectionFormState>, ConnectionSelectAnchorStore),
}
impl FormOwner {
    pub(in crate::views) fn state<'a>(&self, cx: &'a App) -> &'a ConnectionFormState {
        match self {
            #[cfg(not(target_family = "wasm"))]
            Self::Desktop(flow) => &flow.read(cx).form,
            Self::Portable(state, _) => state.read(cx),
        }
    }
    pub(in crate::views) fn update<R>(
        &self,
        cx: &mut App,
        change: impl FnOnce(&mut ConnectionFormState) -> R,
    ) -> R {
        self.update_with(cx, |state, _| change(state))
    }
    pub(in crate::views) fn update_with<R>(
        &self,
        cx: &mut App,
        change: impl FnOnce(&mut ConnectionFormState, &mut App) -> R,
    ) -> R {
        match self {
            #[cfg(not(target_family = "wasm"))]
            Self::Desktop(flow) => flow.update(cx, |flow, cx| {
                let r = flow.update_form_interaction(cx, |state, cx| change(state, cx));
                cx.notify();
                r
            }),
            Self::Portable(state, _) => state.update(cx, |state, cx| {
                let r = change(state, cx);
                cx.notify();
                r
            }),
        }
    }
    pub(in crate::views) fn anchors(&self, _cx: &App) -> ConnectionSelectAnchorStore {
        match self {
            #[cfg(not(target_family = "wasm"))]
            Self::Desktop(flow) => flow.read(_cx).select_anchor_store(),
            Self::Portable(_, anchors) => anchors.clone(),
        }
    }
}

#[cfg(not(target_family = "wasm"))]
impl ConnectionFlowEntity {
    // Both pointer and keyboard navigation can hide the field owning the window's IME range.
    pub(super) fn update_form_interaction<R>(
        &mut self,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut ConnectionFormState, &mut Context<Self>) -> R,
    ) -> R {
        let login_focus = |state: &ConnectionFormState| {
            state
                .form
                .as_ref()
                .filter(|form| form.login_actions_open())
                .map(|form| form.field_focused.then_some(form.focused_field))
        };
        let before = login_focus(&self.form);
        let result = change(&mut self.form, cx);
        let after = login_focus(&self.form);
        if before.is_some()
            && after.is_none()
            && let Some(form) = self.form.form.as_mut()
        {
            if form.transport == NewConnectionTransport::Ssh {
                form.blur_login_input();
            } else {
                // The new transport has already chosen its own initial field.
                form.login_editor.variable_menu = false;
            }
        }
        if before != after {
            cx.emit(crate::entity::ConnectionFlowEvent::LoginInputFocusChanged);
        }
        result
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
#[gpui::test]
fn login_actions_menu_keeps_the_send_selection_and_releases_other_ime_targets(
    cx: &mut gpui::TestAppContext,
) {
    use crate::entity::ConnectionFlowEvent;
    use crate::form_state::ConnectionFormDrawer;
    use NewConnectionField::{LoginExpect, LoginText};

    let flow = cx.new(ConnectionFlowEntity::new);
    let owner = FormOwner::Desktop(flow.clone());
    flow.update(cx, |flow, cx| {
        let mut form = NewConnectionForm::default();
        form.active_drawer = Some(ConnectionFormDrawer::LoginActions);
        form.login_editor.enabled = true;
        form.login_editor.current_mut().regex = true;
        flow.form.replace_with_new_form(form);
        flow.focus_form_input(LoginText, cx);
    });
    let mut events = cx.events::<ConnectionFlowEvent, _>(&flow);
    let toggle = |cx: &mut gpui::TestAppContext| {
        cx.update(|cx| {
            owner.update(cx, |state| {
                state.form.as_mut().unwrap().toggle_login_variables()
            })
        });
    };
    toggle(cx);
    assert!(
        events.try_recv().is_err(),
        "the send selection must survive opening the menu"
    );
    flow.update(cx, |flow, cx| {
        assert!(flow.form.form.as_ref().unwrap().login_editor.variable_menu);
        flow.focus_form_input(LoginExpect, cx);
        assert!(!flow.form.form.as_ref().unwrap().login_editor.variable_menu);
    });
    toggle(cx);
    assert_eq!(
        events.try_recv().unwrap(),
        ConnectionFlowEvent::LoginInputFocusChanged
    );
    cx.read(|cx| {
        let form = owner.state(cx).form.as_ref().unwrap();
        assert!(form.login_editor.variable_menu);
        assert!(!form.field_focused);
    });
}
