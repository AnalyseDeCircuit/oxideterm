use super::*;
use crate::form_state::NewConnectionTransport;
use gpui::px;
use oxideterm_i18n::Locale;

#[gpui::test]
fn browser_studio_switches_between_available_protocols(cx: &mut gpui::TestAppContext) {
    use crate::views::{
        BrowserConnectionCapabilities, PortableConnectionFormEnvironment,
        PortableConnectionFormView,
    };

    for bluetooth in [false, true] {
        let (view, window) = cx.add_window_view(|_, cx| {
            let mut tokens = oxideterm_theme::default_tokens();
            tokens.apply_motion(oxideterm_theme::UiMotionProfile::Off);
            let mut env = PortableConnectionFormEnvironment::new(ConnectionsEnvironment {
                tokens,
                i18n: I18n::new(Locale::En),
            });
            env.form.browser = Some(BrowserConnectionCapabilities {
                simulated_profiles: true,
                bluetooth,
            });
            PortableConnectionFormView::new(NewConnectionTransport::Ssh, env, cx)
        });
        window.simulate_resize(gpui::size(px(1000.0), px(750.0)));
        window.update(|w, app| w.draw(app).clear(app));
        assert_eq!(
            window
                .debug_bounds("new-connection-transport-Ble")
                .is_some(),
            bluetooth,
        );
        assert!(
            window
                .debug_bounds("new-connection-transport-Ftp")
                .is_none()
        );
        assert!(window.debug_bounds("ssh-summary-Route").is_none());
        assert!(window.debug_bounds("ssh-summary-Terminal").is_none());
        assert!(window.debug_bounds("ssh-summary-Notes").is_some());
        let options = window.debug_bounds("ssh-summary-SshSecurity").unwrap();
        window.simulate_click(options.center(), gpui::Modifiers::default());
        window.simulate_keystrokes("tab");
        view.read_with(window, |v, app| {
            assert!(!v.form(app).unwrap().field_focused)
        });
        window.simulate_keystrokes("escape");
        let sftp = window
            .debug_bounds("new-connection-transport-StandaloneSftp")
            .unwrap();
        window.simulate_click(sftp.center(), gpui::Modifiers::default());
        window.update(|w, app| w.draw(app).clear(app));
        assert!(
            window
                .debug_bounds("standalone-sftp-summary-Route")
                .is_none()
        );
        view.read_with(window, |view, app| {
            assert_eq!(
                view.form(app).unwrap().transport,
                NewConnectionTransport::StandaloneSftp
            );
        });
        assert!(
            window
                .debug_bounds("new-connection-transport-Ssh")
                .is_some()
        );
        assert!(
            window
                .debug_bounds("new-connection-transport-Tunnel")
                .is_none()
        );
    }
}

#[gpui::test]
fn studio_switches_protocols_without_replaying_the_backdrop_or_dialog(
    cx: &mut gpui::TestAppContext,
) {
    use crate::views::{PortableConnectionFormEnvironment, PortableConnectionFormView};

    let mut tokens = oxideterm_theme::default_tokens();
    tokens.apply_motion(oxideterm_theme::UiMotionProfile::Normal);
    let (view, window) = cx.add_window_view(|_, cx| {
        let env = PortableConnectionFormEnvironment::new(ConnectionsEnvironment {
            tokens,
            i18n: I18n::new(Locale::En),
        });
        PortableConnectionFormView::new(NewConnectionTransport::Ssh, env, cx)
    });
    window.simulate_resize(gpui::size(px(1280.), px(1000.)));
    window.update(|w, cx| w.draw(cx).clear(cx));
    window
        .executor()
        .advance_clock(std::time::Duration::from_secs(1));
    let check_frame = |window: &mut gpui::VisualTestContext| {
        window.update(|w, cx| {
            w.draw(cx).clear(cx);
            let viewport = w.viewport_size().scale(w.scale_factor());
            let quads = w.painted_quads();
            let scrim = gpui::Hsla::from(oxideterm_gpui_ui::modal::dialog_backdrop_color());
            assert!(
                quads.iter().any(|q| {
                    q.bounds.size == viewport && q.background.as_solid() == Some(scrim)
                }),
                "the workspace should stay dimmed"
            );
            let surface = gpui::Hsla::from(gpui::rgb(tokens.ui.bg_elevated));
            assert!(
                quads.iter().any(|q| {
                    q.bounds.size.width / viewport.width > 0.5
                        && q.bounds.size.height / viewport.height > 0.5
                        && q.background.as_solid() == Some(surface)
                }),
                "the studio should stay opaque"
            );
        });
    };
    check_frame(window);
    // Inspect the first frame after each click, before another spring can settle.
    for (selector, transport) in [
        ("new-connection-transport-Tunnel", None),
        (
            "new-connection-transport-StandaloneSftp",
            Some(NewConnectionTransport::StandaloneSftp),
        ),
        ("new-connection-transport-Tunnel", None),
        (
            "new-connection-transport-Ssh",
            Some(NewConnectionTransport::Ssh),
        ),
    ] {
        let row = window.debug_bounds(selector).unwrap();
        window.simulate_click(row.center(), gpui::Modifiers::default());
        check_frame(window);
        view.read_with(window, |view, app| {
            let form = view.form(app).unwrap();
            if let Some(transport) = transport {
                assert_eq!(form.transport, transport);
                // Tunnel drafts also default to SSH; the transport alone cannot prove exit.
                assert_eq!(form.tunnel_target_host, "");
            } else {
                assert_eq!(form.tunnel_target_host, "127.0.0.1");
            }
        });
    }
}

#[gpui::test]
fn portable_catalog_duplicate_submits_a_new_ssh_profile_without_connecting(
    cx: &mut gpui::TestAppContext,
) {
    use crate::views::portable_form::PortableProtocolDraft;
    use crate::views::{
        PortableConnectionFormEnvironment, PortableConnectionFormEvent, PortableConnectionFormView,
    };
    use gpui::Focusable;
    use std::cell::RefCell;

    let (form, window) = cx.add_window_view(|_, cx| {
        let mut draft = NewConnectionForm::for_transport(NewConnectionTransport::Ssh);
        draft.name = "Server Copy".into();
        draft.host = "server.test".into();
        draft.username = "ops".into();
        let env = PortableConnectionFormEnvironment::new(ConnectionsEnvironment {
            tokens: oxideterm_theme::default_tokens(),
            i18n: I18n::new(Locale::En),
        });
        PortableConnectionFormView::duplicate_ssh("original".into(), draft, env, cx)
    });
    let submitted = Rc::new(RefCell::new(Vec::new()));
    let _subscription = window.update(|w, app| {
        w.focus(&form.read(app).focus_handle(app), app);
        let submitted = submitted.clone();
        app.subscribe(&form, move |_, event: &PortableConnectionFormEvent, _| {
            let PortableConnectionFormEvent::Save(draft) = event else {
                panic!("expected save only")
            };
            let PortableProtocolDraft::Ssh(endpoint, _) = &draft.protocol else {
                panic!("expected SSH")
            };
            submitted.borrow_mut().push((
                draft.profile_id.clone(),
                draft.name.clone(),
                endpoint.host.clone(),
            ));
        })
    });
    window.simulate_keystrokes("enter");
    assert_eq!(
        *submitted.borrow(),
        [(None, "Server Copy".into(), "server.test".into())]
    );
}
