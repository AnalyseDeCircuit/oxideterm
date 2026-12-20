#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_log_prompt_response_preserves_remember_confirmation() {
        // The prompt view already reports the checkbox state for confirmation;
        // treating `1` as a dismissal would silently discard the choice and
        // leave the log unstarted.
        assert_eq!(session_log_prompt_response(0), Some(false));
        assert_eq!(session_log_prompt_response(1), Some(true));
        assert_eq!(session_log_prompt_response(2), None);
        assert_eq!(session_log_prompt_response(usize::MAX), None);
    }

    #[gpui::test]
    fn session_log_prompt_routes_remember_and_cancel_choices(cx: &mut gpui::TestAppContext) {
        // Drive the view directly: the prompt wiring only forwards emitted
        // responses, so the keyboard contract lives here.
        let (view, cx) = cx.add_window_view(|_, cx| SessionLogDirectoryPromptView {
            tokens: oxideterm_theme::default_tokens(),
            title: "Choose log directory".into(),
            directory: "C:/logs".into(),
            remember_label: "Remember".into(),
            cancel_label: "Cancel".into(),
            confirm_label: "Start".into(),
            remember: false,
            focus: cx.focus_handle(),
            focused: PromptFocus::Remember,
        });
        let window_handle = cx.update(|window, app| {
            let focus = view.read(app).focus.clone();
            focus.focus(window, app);
            window.window_handle()
        });
        cx.run_until_parked();

        // Space on the checkbox toggles it without confirming.
        cx.dispatch_keystroke(window_handle, gpui::Keystroke::parse("space").unwrap());
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert!(view.remember);
            assert_eq!(view.focused, PromptFocus::Remember);
        });

        // Tab moves to cancel, Shift+Tab wraps back to the checkbox.
        cx.dispatch_keystroke(window_handle, gpui::Keystroke::parse("tab").unwrap());
        cx.run_until_parked();
        view.read_with(cx, |view, _| assert_eq!(view.focused, PromptFocus::Cancel));
        cx.dispatch_keystroke(window_handle, gpui::Keystroke::parse("shift-tab").unwrap());
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert_eq!(view.focused, PromptFocus::Remember)
        });

        // Enter on the checkbox confirms and reports the remembered state.
        let responses = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let recorded = responses.clone();
        let subscription = cx.update(|_, app| {
            app.subscribe(&view, move |_, response: &PromptResponse, _| {
                recorded.borrow_mut().push(response.0);
            })
        });
        cx.dispatch_keystroke(window_handle, gpui::Keystroke::parse("enter").unwrap());
        cx.run_until_parked();
        assert_eq!(responses.borrow().as_slice(), &[1]);
        drop(subscription);
    }

    #[gpui::test]
    fn session_log_prompt_click_controls_submit_expected_responses(cx: &mut gpui::TestAppContext) {
        // The prompt is the only place a user chooses where the log goes, so a
        // click on the checkbox must change the reported choice instead of only
        // moving focus, and the footer buttons must carry the clicked action.
        let (view, cx) = cx.add_window_view(|_, cx| SessionLogDirectoryPromptView {
            tokens: oxideterm_theme::default_tokens(),
            title: "Choose log directory".into(),
            directory: "C:/logs".into(),
            remember_label: "Remember".into(),
            cancel_label: "Cancel".into(),
            confirm_label: "Start".into(),
            remember: false,
            focus: cx.focus_handle(),
            focused: PromptFocus::Remember,
        });
        cx.simulate_resize(gpui::size(gpui::px(680.0), gpui::px(420.0)));
        let responses = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let recorded = responses.clone();
        let _subscription = cx.update(|_, app| {
            app.subscribe(&view, move |_, response: &PromptResponse, _| {
                recorded.borrow_mut().push(response.0);
            })
        });

        cx.update(|window, cx| window.draw(cx).clear(cx));
        let remember = cx.debug_bounds(REMEMBER_SELECTOR).expect(REMEMBER_SELECTOR);
        let cancel = cx.debug_bounds(CANCEL_SELECTOR).expect(CANCEL_SELECTOR);
        let confirm = cx.debug_bounds(CONFIRM_SELECTOR).expect(CONFIRM_SELECTOR);

        // Clicking the unchecked box selects "remember" without submitting.
        cx.simulate_click(remember.center(), gpui::Modifiers::default());
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert!(view.remember);
            assert_eq!(view.focused, PromptFocus::Remember);
        });
        assert!(responses.borrow().is_empty());

        // A second click clears it again, so the box reflects the click target.
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.simulate_click(remember.center(), gpui::Modifiers::default());
        cx.run_until_parked();
        view.read_with(cx, |view, _| assert!(!view.remember));

        // Cancelling submits the dismissal response and not the choice.
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.simulate_click(cancel.center(), gpui::Modifiers::default());
        cx.run_until_parked();
        assert_eq!(responses.borrow().as_slice(), &[2]);

        // Confirming with an unchecked box reports "do not remember".
        responses.borrow_mut().clear();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.simulate_click(confirm.center(), gpui::Modifiers::default());
        cx.run_until_parked();
        assert_eq!(responses.borrow().as_slice(), &[0]);

        // Confirming after checking the box reports "remember this directory".
        responses.borrow_mut().clear();
        view.update(cx, |view, cx| {
            view.remember = true;
            cx.notify();
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.simulate_click(confirm.center(), gpui::Modifiers::default());
        cx.run_until_parked();
        assert_eq!(responses.borrow().as_slice(), &[1]);
    }
}
