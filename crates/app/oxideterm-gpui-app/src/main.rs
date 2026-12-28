// The native GPUI app is a Windows GUI process. Without this subsystem flag,
// Windows launches a console host for the installed app and closing that
// console also terminates OxideTerm.
#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod app_icon;
mod assets;
mod bundled_fonts;
mod keybindings;
mod logging;
mod migration_snapshot;
mod platform;
mod portable_bootstrap;
mod single_instance;
mod window_placement;
mod workspace;

use std::{ffi::OsString, path::PathBuf};

use gpui::{App, AppContext, actions};
#[cfg(target_os = "windows")]
use oxideterm_i18n::I18n;
use oxideterm_settings::{
    AppearanceSettings, DisplayProtocolPreference, GpuBackendPreference, PersistedSettings,
    RenderProfile, SettingsStore, WindowUiState,
};
use zeroize::Zeroizing;

use crate::assets::NativeAssets;
use crate::window_placement::{default_window_bounds, initial_window_bounds};
use crate::workspace::{WorkspaceApp, WorkspaceWindowShell};

actions!(oxideterm, [Quit]);
use oxideterm_gpui_shell::shortcuts::*;

const GPU_BACKEND_ENV: &str = "OXIDETERM_GPU_BACKEND";
const DISPLAY_PROTOCOL_ENV: &str = "OXIDETERM_DISPLAY_PROTOCOL";
const RENDER_PROFILE_ENV: &str = "OXIDETERM_RENDER_PROFILE";
const GRAPHICS_STARTUP_RETRY_HINT: &str = "Try relaunching with OXIDETERM_RENDER_PROFILE=compatibility. \
     On Linux, try --safe-render or OXIDETERM_GPU_BACKEND=software.";

fn main() {
    oxideterm_environment::init_app_version(env!("CARGO_PKG_VERSION"));
    oxideterm_network_proxy::ensure_rustls_crypto_provider();

    let native_launch_args = native_launch_args().unwrap_or_else(|error| {
        eprintln!("invalid OxideTerm launch arguments: {error}");
        std::process::exit(2);
    });

    // Match Tauri's startup ordering: portable detection and instance handling
    // happen before any settings or connection stores choose their data path.
    if let Err(error) = oxideterm_portable_runtime::initialize_portable_runtime() {
        eprintln!("failed to initialize OxideTerm portable runtime: {error}");
        std::process::exit(1);
    }
    apply_startup_graphics_overrides(&native_launch_args.graphics, native_launch_args.offline);
    let single_instance = single_instance::acquire_or_forward(
        native_launch_args.handoff_path.clone(),
        native_launch_args.connection_launch,
        native_launch_args.oxide_import_path.clone(),
    )
    .unwrap_or_else(|error| {
        eprintln!("failed to initialize OxideTerm single-instance guard: {error}");
        std::process::exit(1);
    });
    let single_instance::SingleInstanceOutcome::Primary {
        _guard: _single_instance_guard,
        receiver: single_instance_rx,
        startup_launch,
    } = single_instance
    else {
        return;
    };
    if let Err(error) = oxideterm_portable_runtime::acquire_portable_instance_lock() {
        eprintln!("failed to initialize OxideTerm portable runtime: {error}");
        std::process::exit(1);
    }
    if matches!(
        oxideterm_portable_runtime::portable_bootstrap_status(),
        Ok(oxideterm_portable_runtime::PortableBootstrapStatus::Locked)
    ) && oxideterm_portable_runtime::keystore::try_portable_auto_unlock().is_err()
    {
        // Automatic-unlock failures must retain the normal password fallback.
        // Avoid including backend details that may identify credential entries.
        eprintln!("portable automatic unlock is unavailable; password unlock is required");
    }
    // Only the primary process may snapshot mutable stores. This still runs
    // before SettingsStore or ConnectionStore can perform migrations.
    let settings_path = oxideterm_settings::default_settings_path();
    if let Err(error) = migration_snapshot::ensure_pre_2_0_migration_snapshot(&settings_path) {
        eprintln!("failed to create the pre-2.0 migration snapshot: {error:#}");
        std::process::exit(1);
    }
    if !oxideterm_portable_runtime::is_portable_mode().unwrap_or_else(|error| {
        eprintln!("failed to determine OxideTerm portable mode: {error}");
        std::process::exit(1);
    }) {
        if let Err(error) = oxideterm_secret_store::vault::initialize_for_settings(&settings_path) {
            eprintln!("failed to initialize OxideTerm credential vault: {error}");
            std::process::exit(1);
        }
    }
    let handoff_launch =
        single_instance::read_connection_launch_file(native_launch_args.handoff_path)
            .unwrap_or_else(|error| {
                eprintln!("failed to read connection launch request: {error}");
                std::process::exit(2);
            });
    let startup_settings_store = SettingsStore::load_default().ok();
    let startup_settings = launch_settings(startup_settings_store.as_ref());
    if startup_launch.as_ref().is_some_and(|launch| {
        !matches!(
            launch,
            oxideterm_ssh_launch::NativeConnectionLaunch::Local(_)
        )
    }) && handoff_launch.is_none()
        && !native_launch_args.launch_from_file
        && !startup_settings.general.external_connection_uris_enabled
    {
        // A disabled external URI must not open an unrelated workspace window.
        return;
    }
    let native_connection_launch = handoff_launch.or_else(|| {
        let launch = startup_launch?;
        if native_launch_args.launch_from_file
            || matches!(
                launch,
                oxideterm_ssh_launch::NativeConnectionLaunch::Local(_)
            )
        {
            Some(launch.into())
        } else {
            // Keep the URI origin through lock-screen deferral so the live policy is checked again.
            single_instance_rx
                .publish(single_instance::SingleInstanceEvent::OpenExternalConnectionUri(launch));
            None
        }
    });
    let settings_path = startup_settings_store.as_ref().map(SettingsStore::path);
    logging::install_panic_hook(&startup_settings, settings_path);
    let _log_guard = match logging::init_file_logging(&startup_settings, settings_path) {
        Ok(guard) => Some(guard),
        Err(error) => {
            eprintln!("failed to initialize OxideTerm file logging: {error:#}");
            None
        }
    };

    if let Some(oxide_path) = native_launch_args.oxide_import_path {
        let _ = single_instance_rx.publish(single_instance::SingleInstanceEvent::OpenOxideFile(
            oxide_path,
        ));
    }
    drop(startup_settings);
    let application = oxideterm_gpui_platform::application().with_assets(NativeAssets);
    let url_event_receiver = single_instance_rx.clone();
    application.on_open_urls(move |urls, cx| {
        let settings = SettingsStore::load_default().ok();
        let external_uris_enabled = launch_settings(settings.as_ref()).general.external_connection_uris_enabled;
        let default_username = whoami::username();
        let mut launches = Vec::new();
        let mut oxide_files = Vec::new();
        for url in urls {
            let url = Zeroizing::new(url);
            if let Some(oxide_path) = file_url_to_oxide_path(&url) {
                oxide_files.push(oxide_path);
                continue;
            }
            if let Some(xshell_path) = oxideterm_ssh_launch::file_url_to_xshell_path(&url) {
                match oxideterm_ssh_launch::parse_xshell_session_file(
                    &xshell_path,
                    Some(&default_username),
                ) {
                    Ok(launch) => launches.push(launch),
                    Err(error) => {
                        let redacted = oxideterm_audit::redact(&error);
                        tracing::warn!(error = %redacted.as_str(), "failed to open Xshell session file");
                    }
                }
                continue;
            }
            if !external_uris_enabled {
                continue;
            }
            match oxideterm_ssh_launch::parse_connection_uri(&url, Some(&default_username)) {
                Ok(launch) => launches.push(launch),
                Err(error) => {
                    let redacted = oxideterm_audit::redact(&error.to_string());
                    tracing::warn!(error = %redacted.as_str(), "failed to open connection URI");
                }
            }
        }
        if cx.windows().is_empty()
            && !cx.has_global::<OpeningPrimaryWindow>()
            && (!launches.is_empty() || !oxide_files.is_empty())
        {
            let initial_launch = (!launches.is_empty()).then(|| launches.remove(0).into());
            for oxide_path in oxide_files.drain(..) {
                let _ = url_event_receiver.publish(
                    single_instance::SingleInstanceEvent::OpenOxideFile(oxide_path),
                );
            }
            open_primary_window(cx, initial_launch, Some(url_event_receiver.clone()), settings, false);
        }
        for oxide_path in oxide_files {
            let _ = url_event_receiver
                .publish(single_instance::SingleInstanceEvent::OpenOxideFile(oxide_path));
        }
        for launch in launches {
            let _ = url_event_receiver
                .publish(single_instance::SingleInstanceEvent::OpenExternalConnectionUri(launch));
        }
    });
    let reopen_single_instance_rx = single_instance_rx.clone();
    application.on_reopen(move |cx| {
        if !cx.windows().is_empty() {
            oxideterm_desktop_presence::show_main_window();
            return;
        }

        // macOS keeps the application alive after closing the last window.
        // Reopening from the Dock should create a fresh workspace window
        // instead of leaving the app windowless.
        if !cx.has_global::<OpeningPrimaryWindow>() {
            open_primary_window(
                cx,
                None,
                Some(reopen_single_instance_rx.clone()),
                SettingsStore::load_default().ok(),
                false,
            );
        }
    });

    application.run(move |cx: &mut App| {
        let startup_settings = launch_settings(startup_settings_store.as_ref());
        oxideterm_desktop_presence::set_keep_running_on_close(
            startup_settings.general.minimize_to_tray_on_close,
        );
        #[cfg(target_os = "windows")]
        {
            // Keep Windows on the proven grayscale path until GPUI subpixel repainting is stable.
            cx.set_text_rendering_mode(gpui::TextRenderingMode::Grayscale);
        }
        app_icon::install_startup_app_icon(startup_settings.appearance.app_icon);
        if let Err(error) =
            bundled_fonts::load_ui_startup_fonts(&startup_settings, &cx.text_system())
        {
            tracing::warn!(
                error = %format!("{error:#}"),
                "failed to load selected bundled terminal font; falling back to system fonts"
            );
        }
        cx.set_global(bundled_fonts::terminal_font_loader(&startup_settings));
        cx.set_global(single_instance_rx.admission());
        cx.activate(true);
        cx.on_action(quit);
        #[cfg(target_os = "macos")]
        platform::install_window_actions(cx);
        cx.bind_keys(platform::app_key_bindings(&startup_settings));
        keybindings::install_keybinding_settings(&startup_settings.keybindings, cx);
        cx.set_menus(platform::app_menus(&startup_settings));
        drop(startup_settings);

        open_primary_window(
            cx,
            native_connection_launch,
            Some(single_instance_rx),
            startup_settings_store,
            true,
        );
    });
}

fn confirm_update_after_initial_workspace() -> std::io::Result<()> {
    // Reaching this point confirms window and workspace construction. The old
    // files are recovery artifacts only and can now be removed without rollback.
    if let Ok(info) = oxideterm_portable_runtime::portable_info()
        && info.is_portable
    {
        oxideterm_update::confirm_applied_portable_update(&info.host_dir)?;
    }

    #[cfg(target_os = "windows")]
    {
        let current_exe = std::env::current_exe()?;
        let install_dir = current_exe.parent().ok_or_else(|| {
            std::io::Error::other(format!(
                "current executable has no install directory: {}",
                current_exe.display()
            ))
        })?;
        oxideterm_update::confirm_applied_windows_update(install_dir)?;
    }
    Ok(())
}

fn open_main_workspace_window(
    cx: &mut App,
    native_connection_launch: Option<oxideterm_ssh_launch::NativeConnectionHandoff>,
    desktop_presence_menu: oxideterm_desktop_presence::DesktopPresenceMenu,
    single_instance_rx: Option<single_instance::SingleInstanceReceiver>,
    window_ui: WindowUiState,
    settings_store: Option<SettingsStore>,
) -> gpui::Task<anyhow::Result<()>> {
    let use_system_titlebar = settings_store
        .as_ref()
        .is_some_and(|store| store.settings().appearance.use_system_titlebar);
    let window_bounds = initial_window_bounds(cx, &window_ui, use_system_titlebar);
    let prepare = cx
        .background_executor()
        .spawn(async move { WorkspaceApp::prepare_startup(settings_store) });
    cx.spawn(async move |cx| {
        let startup = prepare.await?;
        let opening = cx.update(|cx| {
            cx.open_window(
                platform::workspace_window_options_with_bounds_and_system_titlebar(
                    window_bounds,
                    use_system_titlebar,
                ),
                move |window, cx| {
                    let desktop_presence_rx = match oxideterm_desktop_presence::install_for_window(
                        window,
                        cx,
                        desktop_presence_menu,
                    ) {
                        Ok(rx) => rx,
                        Err(error) => {
                            tracing::warn!(
                                error = %format!("{error:#}"),
                                "failed to install OxideTerm desktop presence integration"
                            );
                            None
                        }
                    };

                    let session = cx.new(|cx| {
                        WorkspaceApp::with_startup(
                            window,
                            cx,
                            desktop_presence_rx,
                            single_instance_rx,
                            startup,
                        )
                        .unwrap_or_else(|err| {
                            panic!(
                                "failed to initialize OxideTerm workspace: {err:#}\n{GRAPHICS_STARTUP_RETRY_HINT}"
                            )
                        })
                    });
                    if let Some(launch) = native_connection_launch
                        && let Err(error) = session.update(cx, |session, cx| {
                            session.open_native_connection_handoff(launch, window, cx)
                        })
                    {
                        let redacted = oxideterm_audit::redact(&error.to_string());
                        tracing::warn!(
                            error = %redacted.as_str(),
                            "failed to open native connection launch"
                        );
                    }
                    let close_session = session.clone();
                    oxideterm_desktop_presence::install_main_window_close_guard(
                        window,
                        cx,
                        move |_window, cx| {
                            close_session
                                .update(cx, |workspace, cx| workspace.request_application_quit(cx));
                            false
                        },
                    );
                    cx.new(|cx| WorkspaceWindowShell::new(session, window, cx))
                },
            )
        });
        opening.await.map(|_| ())
    })
}

// A failed early read still permits bootstrap. Only a successfully loaded
// store, including its write protection and revision, may enter the workspace.
fn launch_settings(
    store: Option<&SettingsStore>,
) -> std::borrow::Cow<'_, oxideterm_settings::PersistedSettings> {
    store
        .map(|store| std::borrow::Cow::Borrowed(store.settings()))
        .unwrap_or_default()
}

// URL and Dock events can arrive before GPUI has inserted the first window.
// Keep routing subsequent launches through the single-instance queue.
struct OpeningPrimaryWindow;
impl gpui::Global for OpeningPrimaryWindow {}

fn open_primary_window(
    cx: &mut App,
    launch: Option<oxideterm_ssh_launch::NativeConnectionHandoff>,
    receiver: Option<single_instance::SingleInstanceReceiver>,
    store: Option<SettingsStore>,
    initial: bool,
) {
    cx.set_global(OpeningPrimaryWindow);
    #[cfg(target_os = "macos")]
    let external_launch = launch.is_some();
    let pending = begin_primary_window(cx, launch, receiver, store);
    cx.spawn(async move |cx| {
        let result = match pending {
            Ok((opening, workspace)) => opening.await.map(|()| workspace),
            Err(error) => Err(error),
        };
        cx.update(|cx| {
            cx.remove_global::<OpeningPrimaryWindow>();
            #[cfg(target_os = "macos")]
            if external_launch && result.is_ok() {
                oxideterm_desktop_presence::show_main_window_for_launch();
            }
            match result {
                Ok(true) if initial => {
                    if let Err(error) = confirm_update_after_initial_workspace() {
                        tracing::warn!(error = %error, "failed to confirm the applied update");
                    }
                }
                Ok(_) => {}
                Err(error) => {
                    let redacted = oxideterm_audit::redact(&format!("{error:#}"));
                    tracing::error!(error = %redacted.as_str(), "OxideTerm could not open a native GPUI window");
                    eprintln!("OxideTerm could not open a native GPUI window: {}\n{GRAPHICS_STARTUP_RETRY_HINT}", redacted.as_str());
                    if initial { cx.quit(); }
                }
            }
        });
    }).detach();
}

fn begin_primary_window(
    cx: &mut App,
    native_connection_launch: Option<oxideterm_ssh_launch::NativeConnectionHandoff>,
    single_instance_rx: Option<single_instance::SingleInstanceReceiver>,
    store: Option<SettingsStore>,
) -> anyhow::Result<(gpui::Task<anyhow::Result<()>>, bool)> {
    let settings = launch_settings(store.as_ref());
    #[cfg(target_os = "windows")]
    let desktop_presence_menu = desktop_presence_menu(&I18n::new(workspace::locale_from_settings(
        settings.general.language,
    )));
    #[cfg(not(target_os = "windows"))]
    let desktop_presence_menu = oxideterm_desktop_presence::DesktopPresenceMenu::default();
    let portable_status = oxideterm_portable_runtime::portable_status_snapshot()?;
    if portable_bootstrap::portable_startup_requires_bootstrap(portable_status.status) {
        let opening = portable_bootstrap::open_portable_bootstrap_window(
            cx,
            portable_status,
            settings.into_owned(),
            native_connection_launch,
            desktop_presence_menu,
            single_instance_rx,
        )?;
        return Ok((opening, false));
    }
    if !portable_status.is_portable {
        let vault_status = oxideterm_secret_store::vault::status_snapshot();
        if portable_bootstrap::vault_startup_requires_bootstrap(vault_status.bootstrap_status) {
            let opening = portable_bootstrap::open_vault_bootstrap_window(
                cx,
                vault_status,
                settings.into_owned(),
                native_connection_launch,
                desktop_presence_menu,
                single_instance_rx,
            )?;
            return Ok((opening, false));
        }
    }

    let window_ui = settings.window_ui.clone();
    drop(settings);
    let opening = open_main_workspace_window(
        cx,
        native_connection_launch,
        desktop_presence_menu,
        single_instance_rx,
        window_ui,
        store,
    );
    Ok((opening, true))
}

struct NativeLaunchArgs {
    handoff_path: Option<PathBuf>,
    connection_launch: Option<oxideterm_ssh_launch::NativeConnectionLaunch>,
    oxide_import_path: Option<PathBuf>,
    launch_from_file: bool,
    graphics: StartupGraphicsArgs,
    offline: bool,
}

fn native_launch_args() -> Result<NativeLaunchArgs, String> {
    parse_native_launch_args(std::env::args_os().skip(1))
}

fn parse_native_launch_args(
    mut args: impl Iterator<Item = OsString>,
) -> Result<NativeLaunchArgs, String> {
    let mut handoff_path = None;
    let mut connection_launch = None;
    let mut oxide_import_path = None;
    let mut launch_from_file = false;
    let mut graphics = StartupGraphicsArgs::default();
    let mut offline = false;
    let default_username = whoami::username();
    while let Some(arg) = args.next() {
        if arg == "--local-launch-stdin" {
            if handoff_path.is_some() || connection_launch.is_some() {
                return Err("only one native launch may be supplied".into());
            }
            connection_launch = Some(oxideterm_ssh_launch::NativeConnectionLaunch::Local(
                oxideterm_ssh_launch::LocalTerminalLaunch::read_from(std::io::stdin().lock())
                    .map_err(str::to_owned)?,
            ));
            continue;
        }
        if arg == "--ssh-launch-file" || arg == "--connection-launch-file" {
            if handoff_path.is_some() || connection_launch.is_some() {
                return Err("only one native connection launch may be supplied".to_string());
            }
            handoff_path =
                Some(args.next().map(PathBuf::from).ok_or_else(|| {
                    "connection launch file argument requires a path".to_string()
                })?);
            continue;
        }
        let candidate_path = PathBuf::from(&arg);
        if is_oxide_bundle_path(&candidate_path) {
            oxide_import_path = Some(candidate_path);
            continue;
        }
        if oxideterm_ssh_launch::is_xshell_launch_path(&candidate_path) {
            if handoff_path.is_some() || connection_launch.is_some() {
                return Err("only one native connection launch may be supplied".to_string());
            }
            connection_launch = Some(oxideterm_ssh_launch::parse_xshell_session_file(
                &candidate_path,
                Some(&default_username),
            )?);
            launch_from_file = true;
            continue;
        }
        let Ok(arg) = arg.into_string() else {
            continue;
        };
        let arg = Zeroizing::new(arg);
        let (flag, value) = arg
            .split_once('=')
            .map_or((arg.as_str(), None), |(flag, value)| (flag, Some(value)));
        match flag {
            "--safe-render" => {
                if value.is_some() {
                    return Err("--safe-render does not take a value".into());
                }
                graphics.safe_render = true;
                continue;
            }
            "--offline" => {
                if value.is_some() {
                    return Err("--offline does not take a value".into());
                }
                offline = true;
                continue;
            }
            "--gpu-backend" => {
                graphics.gpu_backend = Some(parse_graphics_option(
                    &mut args,
                    flag,
                    value,
                    "auto, vulkan, opengl, software",
                    GpuBackendPreference::parse_token,
                )?);
                continue;
            }
            "--display-protocol" => {
                graphics.display_protocol = Some(parse_graphics_option(
                    &mut args,
                    flag,
                    value,
                    "auto, wayland, x11",
                    DisplayProtocolPreference::parse_token,
                )?);
                continue;
            }
            "--render-profile" => {
                graphics.render_profile = Some(parse_graphics_option(
                    &mut args,
                    flag,
                    value,
                    "auto, quality, low-power, compatibility",
                    parse_render_profile_token,
                )?);
                continue;
            }
            _ => {}
        }
        if !looks_like_connection_uri(&arg) {
            continue;
        }
        if handoff_path.is_some() || connection_launch.is_some() {
            return Err("only one native connection launch may be supplied".to_string());
        }
        connection_launch = Some(
            oxideterm_ssh_launch::parse_connection_uri(&arg, Some(&default_username))
                .map_err(|error| error.to_string())?,
        );
    }
    Ok(NativeLaunchArgs {
        handoff_path,
        connection_launch,
        oxide_import_path,
        launch_from_file,
        graphics,
        offline,
    })
}

fn is_oxide_bundle_path(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("oxide"))
}

fn file_url_to_oxide_path(raw_url: &str) -> Option<PathBuf> {
    let url = url::Url::parse(raw_url.trim()).ok()?;
    if url.scheme() != "file" {
        return None;
    }
    let path = url.to_file_path().ok()?;
    is_oxide_bundle_path(&path).then_some(path)
}

fn parse_graphics_option<T>(
    args: &mut impl Iterator<Item = OsString>,
    flag: &str,
    value: Option<&str>,
    allowed: &str,
    parse: impl FnOnce(&str) -> Option<T>,
) -> Result<T, String> {
    let missing = || format!("{flag} requires a value: {allowed}");
    let invalid = || format!("invalid value for {flag}; expected one of: {allowed}");
    let next;
    let value = match value {
        Some(value) => value,
        None => {
            next = Zeroizing::new(
                args.next()
                    .ok_or_else(missing)?
                    .into_string()
                    .map_err(|_| invalid())?,
            );
            if next.starts_with("--") {
                return Err(missing());
            }
            next.as_str()
        }
    };
    if value.trim().is_empty() {
        return Err(missing());
    }
    parse(value).ok_or_else(invalid)
}

fn parse_render_profile_token(value: &str) -> Option<RenderProfile> {
    match value.trim().to_ascii_lowercase().as_str() {
        "auto" => Some(RenderProfile::Auto),
        "quality" => Some(RenderProfile::Quality),
        "low-power" => Some(RenderProfile::LowPower),
        "compatibility" => Some(RenderProfile::Compatibility),
        _ => None,
    }
}

#[derive(Default)]
struct StartupGraphicsArgs {
    safe_render: bool,
    gpu_backend: Option<GpuBackendPreference>,
    display_protocol: Option<DisplayProtocolPreference>,
    render_profile: Option<RenderProfile>,
}

#[derive(Default)]
struct StartupGraphicsEnv {
    safe_render: bool,
    gpu_backend: Option<GpuBackendPreference>,
    display_protocol: Option<DisplayProtocolPreference>,
    render_profile: Option<RenderProfile>,
}

#[derive(Debug, PartialEq, Eq)]
struct ResolvedStartupGraphics {
    gpu_backend: GpuBackendPreference,
    display_protocol: DisplayProtocolPreference,
    render_profile_override: Option<RenderProfile>,
}

fn resolve_startup_graphics(
    cli: &StartupGraphicsArgs,
    env: &StartupGraphicsEnv,
    settings: &AppearanceSettings,
) -> ResolvedStartupGraphics {
    ResolvedStartupGraphics {
        gpu_backend: cli
            .gpu_backend
            .or(cli.safe_render.then_some(GpuBackendPreference::OpenGl))
            .or(env.gpu_backend)
            .or(env.safe_render.then_some(GpuBackendPreference::OpenGl))
            .unwrap_or(settings.gpu_backend),
        display_protocol: cli
            .display_protocol
            .or(cli.safe_render.then_some(DisplayProtocolPreference::X11))
            .or(env.display_protocol)
            .or(env.safe_render.then_some(DisplayProtocolPreference::X11))
            .unwrap_or(settings.display_protocol),
        render_profile_override: cli
            .render_profile
            .or(cli.safe_render.then_some(RenderProfile::Compatibility))
            .or(env.render_profile)
            .or(env.safe_render.then_some(RenderProfile::Compatibility)),
    }
}

fn apply_startup_graphics_overrides(cli: &StartupGraphicsArgs, offline_cli: bool) {
    let env = StartupGraphicsEnv {
        safe_render: std::env::var("OXIDETERM_SAFE_RENDER").is_ok_and(|value| {
            matches!(
                value.trim().to_ascii_lowercase().as_str(),
                "1" | "true" | "yes"
            )
        }),
        gpu_backend: std::env::var(GPU_BACKEND_ENV)
            .ok()
            .and_then(|value| GpuBackendPreference::parse_token(&value)),
        display_protocol: std::env::var(DISPLAY_PROTOCOL_ENV)
            .ok()
            .and_then(|value| DisplayProtocolPreference::parse_token(&value)),
        render_profile: workspace::render_profile_from_env(),
    };
    let appearance = std::fs::read_to_string(oxideterm_settings::default_settings_path())
        .ok()
        .map(Zeroizing::new)
        .and_then(|json| serde_json::from_str::<PersistedSettings>(&json).ok())
        .map(|settings| settings.appearance)
        .unwrap_or_default();
    let graphics = resolve_startup_graphics(cli, &env, &appearance);

    // SAFETY: This is called only during single-threaded startup, before instance
    // handling, logging, or GPUI can start threads that read the environment.
    unsafe {
        if offline_cli {
            std::env::set_var(oxideterm_settings::OFFLINE_MODE_ENV, "1");
        }
        if graphics.gpu_backend != GpuBackendPreference::Auto || cli.gpu_backend.is_some() {
            std::env::set_var(GPU_BACKEND_ENV, graphics.gpu_backend.as_env_value());
        }
        if graphics.display_protocol != DisplayProtocolPreference::Auto
            || cli.display_protocol.is_some()
        {
            std::env::set_var(
                DISPLAY_PROTOCOL_ENV,
                graphics.display_protocol.as_env_value(),
            );
        }
        if let Some(profile) = graphics.render_profile_override {
            let value = match profile {
                RenderProfile::Auto => "auto",
                RenderProfile::Quality => "quality",
                RenderProfile::LowPower => "low-power",
                RenderProfile::Compatibility => "compatibility",
            };
            std::env::set_var(RENDER_PROFILE_ENV, value);
        }
        #[cfg(target_os = "linux")]
        if graphics.gpu_backend == GpuBackendPreference::Software
            && std::env::var_os("LIBGL_ALWAYS_SOFTWARE").is_none()
        {
            std::env::set_var("LIBGL_ALWAYS_SOFTWARE", "1");
        }
    }
}

fn looks_like_connection_uri(value: &str) -> bool {
    value
        .trim_start()
        .split_once(':')
        .is_some_and(|(scheme, _)| {
            oxideterm_ssh_launch::SUPPORTED_CONNECTION_URI_SCHEMES
                .iter()
                .any(|candidate| scheme.eq_ignore_ascii_case(candidate))
        })
}

fn quit(_: &Quit, cx: &mut App) {
    cx.defer(|cx| {
        let session = cx.windows().into_iter().find_map(|window| {
            window
                .downcast::<WorkspaceWindowShell>()
                .and_then(|window| window.read(cx).ok().map(|shell| shell.session_entity()))
        });
        if let Some(session) = session {
            session.update(cx, |workspace, cx| workspace.request_application_quit(cx));
        } else {
            workspace::request_app_quit(cx);
        }
    });
}

#[cfg(target_os = "windows")]
fn desktop_presence_menu(i18n: &I18n) -> oxideterm_desktop_presence::DesktopPresenceMenu {
    oxideterm_desktop_presence::DesktopPresenceMenu {
        app_name: i18n.t("menu.app"),
        show_main_window: i18n.t("menu.show_main_window"),
        hide_main_window: i18n.t("menu.hide_main_window"),
        new_connection: i18n.t("layout.empty.new_connection"),
        settings: i18n.t("menu.settings"),
        check_for_updates: i18n.t("settings_view.help.check_update"),
        quit: i18n.t("menu.quit"),
    }
}

#[cfg(test)]
mod startup_graphics_tests {
    use super::*;

    #[test]
    fn native_launch_parses_graphics_flags_and_rejects_bad_values() {
        let parsed = parse_native_launch_args(
            [
                "--safe-render",
                "--offline",
                "--gpu-backend=software",
                "--display-protocol",
                "x11",
                "--render-profile",
                "compatibility",
            ]
            .into_iter()
            .map(OsString::from),
        )
        .unwrap();
        assert!(parsed.graphics.safe_render);
        assert!(parsed.offline);
        assert_eq!(
            parsed.graphics.gpu_backend,
            Some(GpuBackendPreference::Software)
        );
        assert_eq!(
            parsed.graphics.display_protocol,
            Some(DisplayProtocolPreference::X11)
        );
        assert_eq!(
            parsed.graphics.render_profile,
            Some(RenderProfile::Compatibility)
        );

        for (args, expected) in [
            (
                &["--gpu-backend=gl"][..],
                "invalid value for --gpu-backend; expected one of: auto, vulkan, opengl, software",
            ),
            (
                &["--display-protocol", "invalid"],
                "invalid value for --display-protocol; expected one of: auto, wayland, x11",
            ),
            (
                &["--render-profile=compat"],
                "invalid value for --render-profile; expected one of: auto, quality, low-power, compatibility",
            ),
            (
                &["--gpu-backend", "--safe-render"],
                "--gpu-backend requires a value: auto, vulkan, opengl, software",
            ),
            (
                &["--display-protocol="],
                "--display-protocol requires a value: auto, wayland, x11",
            ),
            (&["--offline=true"][..], "--offline does not take a value"),
            (
                &["--render-profile"],
                "--render-profile requires a value: auto, quality, low-power, compatibility",
            ),
        ] {
            let error = parse_native_launch_args(args.iter().copied().map(OsString::from)).err();
            assert_eq!(error.as_deref(), Some(expected), "{args:?}");
        }
    }

    #[test]
    fn startup_graphics_resolves_each_override_before_persisted_defaults() {
        use DisplayProtocolPreference::{Wayland, X11};
        use GpuBackendPreference::{OpenGl, Software, Vulkan};
        use RenderProfile::{Compatibility, LowPower, Quality};

        let mut saved = serde_json::to_value(PersistedSettings::default()).unwrap();
        saved["appearance"]["gpuBackend"] = serde_json::json!("vulkan");
        saved["appearance"]["displayProtocol"] = serde_json::json!("wayland");
        saved["appearance"]["renderProfile"] = serde_json::json!("low-power");
        let settings = serde_json::from_value::<PersistedSettings>(saved)
            .unwrap()
            .appearance;
        assert_eq!(settings.render_profile, LowPower);

        let mut cli = StartupGraphicsArgs {
            safe_render: true,
            gpu_backend: Some(GpuBackendPreference::Auto),
            display_protocol: Some(DisplayProtocolPreference::Auto),
            render_profile: Some(RenderProfile::Auto),
        };
        let mut env = StartupGraphicsEnv {
            safe_render: true,
            gpu_backend: Some(Software),
            display_protocol: Some(Wayland),
            render_profile: Some(Quality),
        };
        let safe_render = ResolvedStartupGraphics {
            gpu_backend: OpenGl,
            display_protocol: X11,
            render_profile_override: Some(Compatibility),
        };

        assert_eq!(
            resolve_startup_graphics(&cli, &env, &settings),
            ResolvedStartupGraphics {
                gpu_backend: GpuBackendPreference::Auto,
                display_protocol: DisplayProtocolPreference::Auto,
                render_profile_override: Some(RenderProfile::Auto),
            }
        );
        cli.display_protocol = None;
        cli.render_profile = None;
        assert_eq!(
            resolve_startup_graphics(&cli, &env, &settings),
            ResolvedStartupGraphics {
                gpu_backend: GpuBackendPreference::Auto,
                display_protocol: X11,
                render_profile_override: Some(Compatibility),
            }
        );
        cli.gpu_backend = None;
        assert_eq!(resolve_startup_graphics(&cli, &env, &settings), safe_render);

        cli.safe_render = false;
        assert_eq!(
            resolve_startup_graphics(&cli, &env, &settings),
            ResolvedStartupGraphics {
                gpu_backend: Software,
                display_protocol: Wayland,
                render_profile_override: Some(Quality),
            }
        );
        env.gpu_backend = None;
        env.display_protocol = None;
        env.render_profile = None;
        assert_eq!(resolve_startup_graphics(&cli, &env, &settings), safe_render);

        env.safe_render = false;
        assert_eq!(
            resolve_startup_graphics(&cli, &env, &settings),
            ResolvedStartupGraphics {
                gpu_backend: Vulkan,
                display_protocol: Wayland,
                render_profile_override: None,
            }
        );
        assert_eq!(
            resolve_startup_graphics(&cli, &env, &AppearanceSettings::default()),
            ResolvedStartupGraphics {
                gpu_backend: GpuBackendPreference::Auto,
                display_protocol: DisplayProtocolPreference::Auto,
                render_profile_override: None,
            }
        );
    }
}
