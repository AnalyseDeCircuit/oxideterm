use std::{
    cell::RefCell,
    mem::size_of,
    os::windows::ffi::OsStrExt as _,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering},
    },
    thread,
};

use anyhow::{Context as _, anyhow};
use gpui::{App, Window};
use raw_window_handle::RawWindowHandle;
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Shell::{
                NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETVERSION,
                NIN_SELECT, NOTIFYICON_VERSION_4, NOTIFYICONDATAW, Shell_NotifyIconW,
            },
            WindowsAndMessaging::{
                AppendMenuW, CS_HREDRAW, CS_VREDRAW, CreatePopupMenu, CreateWindowExW,
                DefWindowProcW, DestroyIcon, DestroyMenu, DestroyWindow, DispatchMessageW,
                GetCursorPos, GetMessageW, GetSystemMetrics, HICON, ICON_BIG, ICON_SMALL,
                IMAGE_ICON, IsIconic, LR_DEFAULTSIZE, LR_LOADFROMFILE, LR_SHARED, LoadImageW,
                MF_SEPARATOR, MF_STRING, MSG, PostMessageW, PostQuitMessage, RegisterClassW,
                RegisterWindowMessageW, SM_CXICON, SM_CXSMICON, SM_CYICON, SM_CYSMICON, SW_HIDE,
                SW_RESTORE, SW_SHOW, SendMessageW, SetForegroundWindow, ShowWindowAsync,
                TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, TRACK_POPUP_MENU_FLAGS,
                TranslateMessage, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_CONTEXTMENU,
                WM_DESTROY, WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP, WM_SETICON,
                WNDCLASSW, WS_OVERLAPPED,
            },
        },
    },
    core::{PCWSTR, w},
};

use crate::{DesktopPresenceDeliverySender, DesktopPresenceEvent, DesktopPresenceMenu};

const TRAY_REFRESH_MESSAGE: u32 = WM_APP + 0x53;
const TRAY_ICON_ID: u32 = 1;
const TRAY_CALLBACK_MESSAGE: u32 = WM_APP + 0x51;
const TRAY_SHUTDOWN_MESSAGE: u32 = WM_APP + 0x52;
const TRAY_NIN_KEYSELECT: u32 = NIN_SELECT + 1;
const TRAY_MENU_SHOW: u32 = 1001;
const TRAY_MENU_HIDE: u32 = 1002;
const TRAY_MENU_NEW_CONNECTION: u32 = 1003;
const TRAY_MENU_SETTINGS: u32 = 1004;
const TRAY_MENU_CHECK_UPDATES: u32 = 1005;
const TRAY_MENU_QUIT: u32 = 1006;

static MAIN_HWND: AtomicIsize = AtomicIsize::new(0);
static TRAY_HWND: AtomicIsize = AtomicIsize::new(0);
static TASKBAR_CREATED_MESSAGE: AtomicU32 = AtomicU32::new(0);
static TRAY_THREAD_STARTED: AtomicBool = AtomicBool::new(false);
static HIDDEN_TO_TRAY: AtomicBool = AtomicBool::new(false);
static QUIT_REQUESTED: AtomicBool = AtomicBool::new(false);
static KEEP_RUNNING_ON_CLOSE: AtomicBool = AtomicBool::new(true);
static EVENT_TX: OnceLock<Mutex<Option<DesktopPresenceDeliverySender>>> = OnceLock::new();
static MENU: OnceLock<Mutex<DesktopPresenceMenu>> = OnceLock::new();

struct AppIconHandles {
    path: PathBuf,
    window_size: (i32, i32),
    tray_size: (i32, i32),
    window: isize,
    tray: isize,
}

impl Drop for AppIconHandles {
    fn drop(&mut self) {
        // Only LR_LOADFROMFILE handles enter the cache. The tray can borrow
        // the window handle on fallback; LR_SHARED resources are never owned.
        unsafe {
            if self.tray != self.window {
                let _ = DestroyIcon(HICON(self.tray as _));
            }
            let _ = DestroyIcon(HICON(self.window as _));
        }
    }
}

// The last entry owns both WM_SETICON slots. Keep recent variants for switching
// back, and pin the tray's actual choice until the shell accepts its replacement.
const ICON_CACHE_LIMIT: usize = 4;
static APP_ICONS: Mutex<Vec<Arc<AppIconHandles>>> = Mutex::new(Vec::new());
thread_local! {
    static TRAY_ICON: RefCell<Option<Arc<AppIconHandles>>> = const { RefCell::new(None) };
}

pub(crate) fn install_for_window(
    window: &mut Window,
    cx: &App,
    menu: DesktopPresenceMenu,
    tx: DesktopPresenceDeliverySender,
) -> anyhow::Result<()> {
    let hwnd = main_window_hwnd(window)?;
    MAIN_HWND.store(hwnd.0 as isize, Ordering::SeqCst);
    apply_current_app_icon_to_window(hwnd);
    set_menu(menu);
    set_event_sender(tx);
    // Keep the receiver alive for a later retry even if spawning fails.
    if let Err(error) = start_tray_thread_once() {
        tracing::warn!(%error, "failed to start Windows tray thread");
    }

    install_main_window_close_guard(window, cx, |_, _| true);

    Ok(())
}

pub(crate) fn set_keep_running_on_close(enabled: bool) {
    KEEP_RUNNING_ON_CLOSE.store(enabled, Ordering::SeqCst);
}

pub(crate) fn install_main_window_close_guard(
    window: &mut Window,
    cx: &App,
    guard: impl Fn(&mut Window, &mut App) -> bool + 'static,
) {
    let hwnd = main_window_hwnd(window).ok();
    window.on_window_should_close(cx, move |window, cx| {
        if QUIT_REQUESTED.load(Ordering::SeqCst) {
            return true;
        }
        if KEEP_RUNNING_ON_CLOSE.load(Ordering::SeqCst)
            && let Some(hwnd) = hwnd
        {
            if TRAY_HWND.load(Ordering::SeqCst) != 0 {
                hide_to_tray(hwnd);
                return false;
            }
            // Never hide the user's only way back into the app. A later close
            // can use the tray again once a retry has actually succeeded.
            if let Err(error) = start_tray_thread_once() {
                tracing::warn!(%error, "failed to restart Windows tray");
            }
        }
        guard(window, cx)
    });
}

pub(crate) fn show_main_window() {
    HIDDEN_TO_TRAY.store(false, Ordering::SeqCst);
    let hwnd = HWND(MAIN_HWND.load(Ordering::SeqCst) as _);
    if hwnd.is_invalid() {
        return;
    }
    unsafe {
        // Restoring a hidden maximized window would discard its current size.
        let show = if IsIconic(hwnd).as_bool() {
            SW_RESTORE
        } else {
            SW_SHOW
        };
        let _ = ShowWindowAsync(hwnd, show);
        let _ = SetForegroundWindow(hwnd);
    }
}

pub(crate) fn hide_main_window() {
    let hwnd = HWND(MAIN_HWND.load(Ordering::SeqCst) as _);
    if !hwnd.is_invalid() {
        hide_hwnd(hwnd);
    }
}

pub(crate) fn request_quit() {
    QUIT_REQUESTED.store(true, Ordering::SeqCst);
    let tray_hwnd = HWND(TRAY_HWND.load(Ordering::SeqCst) as _);
    if !tray_hwnd.is_invalid() {
        remove_tray_icon(tray_hwnd);
        unsafe {
            let _ = PostMessageW(Some(tray_hwnd), TRAY_SHUTDOWN_MESSAGE, WPARAM(0), LPARAM(0));
        }
    }
}

fn load_file_icon_sized(wide_path: &[u16], width: i32, height: i32) -> anyhow::Result<HICON> {
    let (cx, cy, flags) = if width > 0 && height > 0 {
        (width, height, LR_LOADFROMFILE)
    } else {
        (0, 0, LR_DEFAULTSIZE | LR_LOADFROMFILE)
    };
    let handle = unsafe {
        LoadImageW(None, PCWSTR(wide_path.as_ptr()), IMAGE_ICON, cx, cy, flags)
            .context("unable to load icon file")?
    };
    Ok(HICON(handle.0))
}

pub(crate) fn set_application_icon(icon_path: &Path) -> anyhow::Result<()> {
    let window_size = unsafe { (GetSystemMetrics(SM_CXICON), GetSystemMetrics(SM_CYICON)) };
    let tray_size = unsafe { (GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON)) };
    let handles = {
        let mut cache = APP_ICONS
            .lock()
            .expect("application icon handle store poisoned");
        let handles = if let Some(index) = cache.iter().position(|icon| {
            icon.path == icon_path && icon.window_size == window_size && icon.tray_size == tray_size
        }) {
            cache.remove(index)
        } else {
            let wide_path = icon_path
                .as_os_str()
                .encode_wide()
                .chain(std::iter::once(0))
                .collect::<Vec<_>>();
            // Preserve default Win32 icon selection for both window slots.
            let window = load_file_icon_sized(&wide_path, 0, 0)
                .with_context(|| format!("unable to load icon {}", icon_path.display()))?;
            let tray = load_file_icon_sized(&wide_path, tray_size.0, tray_size.1).unwrap_or(window);
            Arc::new(AppIconHandles {
                path: icon_path.to_owned(),
                window_size,
                tray_size,
                window: window.0 as isize,
                tray: tray.0 as isize,
            })
        };
        if cache.len() == ICON_CACHE_LIMIT {
            cache.remove(0);
        }
        cache.push(handles.clone());
        handles
    };

    let main_hwnd = HWND(MAIN_HWND.load(Ordering::SeqCst) as _);
    if !main_hwnd.is_invalid() {
        apply_app_icon_to_window(main_hwnd, handles.window);
    }

    let tray_hwnd = HWND(TRAY_HWND.load(Ordering::SeqCst) as _);
    if !tray_hwnd.is_invalid() {
        unsafe { PostMessageW(Some(tray_hwnd), TRAY_REFRESH_MESSAGE, WPARAM(0), LPARAM(0)) }
            .context("failed to request tray icon refresh")?;
    }
    Ok(())
}

fn current_app_icon() -> Option<Arc<AppIconHandles>> {
    APP_ICONS
        .lock()
        .expect("application icon handle store poisoned")
        .last()
        .cloned()
}

fn refresh_tray_icon(hwnd: HWND) -> anyhow::Result<()> {
    let Some(icons) = current_app_icon() else {
        return Ok(());
    };
    if TRAY_ICON.with_borrow(|active| {
        active
            .as_ref()
            .is_some_and(|icon| Arc::ptr_eq(icon, &icons))
    }) {
        return Ok(());
    }
    let mut data = base_notify_icon_data(hwnd);
    data.uFlags = NIF_ICON;
    data.hIcon = HICON(icons.tray as _);
    if !unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) }.as_bool() {
        return Err(anyhow!("Shell_NotifyIconW(NIM_MODIFY) failed"));
    }
    TRAY_ICON.set(Some(icons));
    Ok(())
}

fn apply_current_app_icon_to_window(hwnd: HWND) {
    if let Some(icons) = current_app_icon() {
        apply_app_icon_to_window(hwnd, icons.window);
    }
}

fn apply_app_icon_to_window(hwnd: HWND, icon: isize) {
    unsafe {
        let _ = SendMessageW(
            hwnd,
            WM_SETICON,
            Some(WPARAM(ICON_BIG as usize)),
            Some(LPARAM(icon)),
        );
        let _ = SendMessageW(
            hwnd,
            WM_SETICON,
            Some(WPARAM(ICON_SMALL as usize)),
            Some(LPARAM(icon)),
        );
    }
}

fn set_event_sender(tx: DesktopPresenceDeliverySender) {
    let mut sender = EVENT_TX
        .get_or_init(|| Mutex::new(None))
        .lock()
        .expect("desktop presence event sender poisoned");
    *sender = Some(tx);
}

fn set_menu(menu: DesktopPresenceMenu) {
    let mut stored = MENU
        .get_or_init(|| Mutex::new(DesktopPresenceMenu::fallback()))
        .lock()
        .expect("desktop presence menu poisoned");
    *stored = menu;
}

fn current_menu() -> DesktopPresenceMenu {
    MENU.get_or_init(|| Mutex::new(DesktopPresenceMenu::fallback()))
        .lock()
        .expect("desktop presence menu poisoned")
        .clone()
}

fn send_event(event: DesktopPresenceEvent) {
    if let Some(tx) = EVENT_TX
        .get_or_init(|| Mutex::new(None))
        .lock()
        .expect("desktop presence event sender poisoned")
        .as_ref()
    {
        let _ = tx.send(event);
    }
}

fn main_window_hwnd(window: &Window) -> anyhow::Result<HWND> {
    // GPUI also exposes Window::window_handle() with a different return type,
    // so call the raw-window-handle trait explicitly here.
    let handle = raw_window_handle::HasWindowHandle::window_handle(window)
        .map_err(|_| anyhow!("unable to read Windows window handle"))?;
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return Err(anyhow!("OxideTerm main window is not a Win32 window"));
    };
    Ok(HWND(handle.hwnd.get() as _))
}

struct TrayThread;

impl Drop for TrayThread {
    fn drop(&mut self) {
        TRAY_HWND.store(0, Ordering::SeqCst);
        TASKBAR_CREATED_MESSAGE.store(0, Ordering::SeqCst);
        if !QUIT_REQUESTED.load(Ordering::SeqCst) && HIDDEN_TO_TRAY.swap(false, Ordering::SeqCst) {
            show_main_window();
        }
        TRAY_THREAD_STARTED.store(false, Ordering::SeqCst);
    }
}

fn start_tray_thread_once() -> anyhow::Result<()> {
    if QUIT_REQUESTED.load(Ordering::SeqCst) || TRAY_THREAD_STARTED.swap(true, Ordering::SeqCst) {
        return Ok(());
    }

    // The spawn closure is dropped on failure too, releasing the single-start claim.
    let owner = TrayThread;
    thread::Builder::new()
        .name("oxideterm-windows-tray".to_string())
        .spawn(move || {
            let _owner = owner;
            if let Err(error) = run_tray_message_loop() {
                tracing::warn!(
                    error = %format!("{error:#}"),
                    "failed to start OxideTerm Windows tray icon"
                );
            }
        })
        .context("failed to spawn Windows tray thread")?;
    Ok(())
}

fn run_tray_message_loop() -> anyhow::Result<()> {
    let module = unsafe { GetModuleHandleW(None).context("unable to get module handle")? };
    let taskbar_created_message = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
    if taskbar_created_message == 0 {
        return Err(anyhow!("failed to register TaskbarCreated message"));
    }
    TASKBAR_CREATED_MESSAGE.store(taskbar_created_message, Ordering::SeqCst);
    let class_name = w!("OxideTermTrayWindow");
    let window_class = WNDCLASSW {
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(tray_window_proc),
        hInstance: module.into(),
        lpszClassName: class_name,
        ..Default::default()
    };

    unsafe {
        RegisterClassW(&window_class);
    }

    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            class_name,
            w!(""),
            WINDOW_STYLE(WS_OVERLAPPED.0),
            0,
            0,
            0,
            0,
            // TaskbarCreated is broadcast only to top-level windows. Keep this
            // window hidden, but do not make it a message-only HWND.
            None,
            None,
            Some(module.into()),
            None,
        )
        .context("failed to create tray message window")?
    };
    let result = dispatch_tray_messages(hwnd);
    TRAY_HWND.store(0, Ordering::SeqCst);
    // Also release a partially initialized icon if NIM_SETVERSION failed.
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
    result
}

fn dispatch_tray_messages(hwnd: HWND) -> anyhow::Result<()> {
    add_tray_icon(hwnd).context("failed to add tray icon")?;
    if QUIT_REQUESTED.load(Ordering::SeqCst) {
        return Ok(());
    }
    let mut message = MSG::default();
    loop {
        match unsafe { GetMessageW(&mut message, None, 0, 0) }.0 {
            -1 => return Err(std::io::Error::last_os_error().into()),
            0 => return Ok(()),
            _ => unsafe {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            },
        }
    }
}

unsafe extern "system" fn tray_window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if is_taskbar_created_message(message, TASKBAR_CREATED_MESSAGE.load(Ordering::SeqCst)) {
        // Explorer removes notification icons when its taskbar restarts. Add
        // the existing icon again and restore the versioned callback contract.
        TRAY_HWND.store(0, Ordering::SeqCst);
        if let Err(error) = add_tray_icon(hwnd) {
            tracing::warn!(
                error = %format!("{error:#}"),
                "failed to restore OxideTerm tray icon"
            );
            unsafe {
                PostQuitMessage(0);
            }
        } else if QUIT_REQUESTED.load(Ordering::SeqCst) {
            unsafe {
                PostQuitMessage(0);
            }
        }
        return LRESULT(0);
    }

    match message {
        TRAY_CALLBACK_MESSAGE => {
            match tray_notification_code(lparam) {
                NIN_SELECT | TRAY_NIN_KEYSELECT | WM_LBUTTONUP | WM_LBUTTONDBLCLK => {
                    send_event(DesktopPresenceEvent::ShowMainWindow)
                }
                WM_RBUTTONUP | WM_CONTEXTMENU => show_tray_menu(hwnd),
                _ => {}
            }
            LRESULT(0)
        }
        TRAY_REFRESH_MESSAGE => {
            if let Err(error) = refresh_tray_icon(hwnd) {
                tracing::warn!(%error, "failed to update Windows tray icon");
            }
            LRESULT(0)
        }
        TRAY_SHUTDOWN_MESSAGE => {
            unsafe {
                PostQuitMessage(0);
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            TRAY_HWND.store(0, Ordering::SeqCst);
            remove_tray_icon(hwnd);
            unsafe {
                PostQuitMessage(0);
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

fn tray_notification_code(lparam: LPARAM) -> u32 {
    // NOTIFYICON_VERSION_4 can pack extra data into the high word of lParam.
    // Routing by the low-word notification code keeps both modern NIN_* and
    // older mouse-message callbacks working.
    (lparam.0 as u32) & 0xffff
}

fn is_taskbar_created_message(message: u32, registered_message: u32) -> bool {
    // Registration failure returns zero, which must never classify a regular
    // window message as an Explorer restart notification.
    registered_message != 0 && message == registered_message
}

fn add_tray_icon(hwnd: HWND) -> anyhow::Result<()> {
    let mut data = base_notify_icon_data(hwnd);
    data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    data.uCallbackMessage = TRAY_CALLBACK_MESSAGE;
    let icons = current_app_icon();
    data.hIcon = match &icons {
        Some(icons) => HICON(icons.tray as _),
        None => load_app_icon().context("failed to load tray icon resource")?,
    };
    set_tip(&mut data, &current_menu().app_name);

    unsafe {
        Shell_NotifyIconW(NIM_ADD, &data)
            .as_bool()
            .then_some(())
            .ok_or_else(|| anyhow!("Shell_NotifyIconW(NIM_ADD) failed"))?;
        data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        Shell_NotifyIconW(NIM_SETVERSION, &data)
            .as_bool()
            .then_some(())
            .ok_or_else(|| anyhow!("Shell_NotifyIconW(NIM_SETVERSION) failed"))?;
    }
    TRAY_ICON.set(icons);
    TRAY_HWND.store(hwnd.0 as isize, Ordering::SeqCst);
    // Cover a main-thread icon change between selecting the image and publishing the HWND.
    refresh_tray_icon(hwnd)
}

fn remove_tray_icon(hwnd: HWND) {
    let data = base_notify_icon_data(hwnd);
    unsafe {
        let _ = Shell_NotifyIconW(NIM_DELETE, &data);
    }
}

fn base_notify_icon_data(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: TRAY_ICON_ID,
        ..Default::default()
    }
}

fn load_app_icon() -> anyhow::Result<HICON> {
    let module = unsafe { GetModuleHandleW(None).context("unable to get module handle")? };
    let (small_w, small_h) =
        unsafe { (GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON)) };
    let (cx, cy, flags) = if small_w > 0 && small_h > 0 {
        (small_w, small_h, LR_SHARED)
    } else {
        (0, 0, LR_DEFAULTSIZE | LR_SHARED)
    };
    let handle = unsafe {
        LoadImageW(
            Some(module.into()),
            PCWSTR(1 as _),
            IMAGE_ICON,
            cx,
            cy,
            flags,
        )
        .context("unable to load embedded icon")?
    };
    Ok(HICON(handle.0))
}

fn set_tip(data: &mut NOTIFYICONDATAW, tip: &str) {
    for (slot, value) in data.szTip.iter_mut().zip(tip.encode_utf16()) {
        *slot = value;
    }
}

fn show_tray_menu(hwnd: HWND) {
    let Ok(menu) = (unsafe { CreatePopupMenu() }) else {
        return;
    };
    let labels = current_menu();

    unsafe {
        append_menu_item(menu, TRAY_MENU_SHOW, &labels.show_main_window);
        append_menu_item(menu, TRAY_MENU_HIDE, &labels.hide_main_window);
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        append_menu_item(menu, TRAY_MENU_NEW_CONNECTION, &labels.new_connection);
        append_menu_item(menu, TRAY_MENU_SETTINGS, &labels.settings);
        append_menu_item(menu, TRAY_MENU_CHECK_UPDATES, &labels.check_for_updates);
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        append_menu_item(menu, TRAY_MENU_QUIT, &labels.quit);

        let mut point = POINT::default();
        if GetCursorPos(&mut point).is_ok() {
            let _ = SetForegroundWindow(hwnd);
            let command = windows::Win32::UI::WindowsAndMessaging::TrackPopupMenu(
                menu,
                TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY | TRACK_POPUP_MENU_FLAGS(0),
                point.x,
                point.y,
                None,
                hwnd,
                None,
            )
            .0 as u32;

            match command {
                TRAY_MENU_SHOW => send_event(DesktopPresenceEvent::ShowMainWindow),
                TRAY_MENU_HIDE => send_event(DesktopPresenceEvent::HideMainWindow),
                TRAY_MENU_NEW_CONNECTION => send_event(DesktopPresenceEvent::NewConnection),
                TRAY_MENU_SETTINGS => send_event(DesktopPresenceEvent::OpenSettings),
                TRAY_MENU_CHECK_UPDATES => send_event(DesktopPresenceEvent::CheckForUpdates),
                TRAY_MENU_QUIT => send_event(DesktopPresenceEvent::Quit),
                _ => {}
            }
            let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        }
        let _ = DestroyMenu(menu);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::{
        Foundation::RECT,
        UI::WindowsAndMessaging::{
            GetWindowRect, IsWindowVisible, IsZoomed, PM_REMOVE, PeekMessageW, SM_CXSCREEN,
            SM_CYSCREEN, SW_MAXIMIZE, SW_MINIMIZE, SW_SHOWNORMAL, ShowWindow, WS_OVERLAPPEDWINDOW,
            WS_POPUP,
        },
    };

    #[test]
    fn tray_restore_preserves_window_bounds_and_unminimizes() {
        fn dispatch_pending_messages() {
            let mut message = MSG::default();
            unsafe {
                while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
        }

        struct TestWindow {
            hwnd: HWND,
            previous_main: isize,
        }
        impl Drop for TestWindow {
            fn drop(&mut self) {
                MAIN_HWND.store(self.previous_main, Ordering::SeqCst);
                unsafe { DestroyWindow(self.hwnd).unwrap() };
            }
        }

        for (name, style, initial_show) in [
            ("normal", WS_OVERLAPPEDWINDOW, SW_SHOWNORMAL),
            ("maximized", WS_OVERLAPPEDWINDOW, SW_MAXIMIZE),
            ("fullscreen", WS_POPUP, SW_SHOW),
        ] {
            unsafe {
                let fullscreen = name == "fullscreen";
                let hwnd = CreateWindowExW(
                    WINDOW_EX_STYLE::default(),
                    w!("STATIC"),
                    w!("OxideTerm tray restore test"),
                    style,
                    if fullscreen { 0 } else { 80 },
                    if fullscreen { 0 } else { 80 },
                    if fullscreen {
                        GetSystemMetrics(SM_CXSCREEN)
                    } else {
                        640
                    },
                    if fullscreen {
                        GetSystemMetrics(SM_CYSCREEN)
                    } else {
                        480
                    },
                    None,
                    None,
                    None,
                    None,
                )
                .unwrap();
                let _window = TestWindow {
                    hwnd,
                    previous_main: MAIN_HWND.swap(hwnd.0 as isize, Ordering::SeqCst),
                };
                let _ = ShowWindow(hwnd, initial_show);
                let mut original = RECT::default();
                GetWindowRect(hwnd, &mut original).unwrap();
                let maximized = name == "maximized";
                assert_eq!(IsZoomed(hwnd).as_bool(), maximized, "{name}");

                hide_main_window();
                dispatch_pending_messages();
                assert!(!IsWindowVisible(hwnd).as_bool(), "{name}");
                show_main_window();
                dispatch_pending_messages();
                assert!(IsWindowVisible(hwnd).as_bool(), "{name}");
                assert_eq!(IsZoomed(hwnd).as_bool(), maximized, "{name}");
                let mut restored = RECT::default();
                GetWindowRect(hwnd, &mut restored).unwrap();
                assert_eq!(restored, original, "{name}");

                let _ = ShowWindow(hwnd, SW_MINIMIZE);
                assert!(IsIconic(hwnd).as_bool(), "{name}");
                hide_main_window();
                dispatch_pending_messages();
                show_main_window();
                dispatch_pending_messages();
                assert!(!IsIconic(hwnd).as_bool(), "{name}");
                assert!(IsWindowVisible(hwnd).as_bool(), "{name}");
                assert_eq!(IsZoomed(hwnd).as_bool(), maximized, "{name}");
                GetWindowRect(hwnd, &mut restored).unwrap();
                assert_eq!(restored, original, "{name}");
            }
        }
    }

    #[test]
    fn tray_notification_code_uses_low_word_only() {
        let packed_lparam = LPARAM(((0x4321_u32 << 16) | WM_CONTEXTMENU) as isize);

        assert_eq!(tray_notification_code(packed_lparam), WM_CONTEXTMENU);
    }

    #[test]
    fn taskbar_created_message_requires_registered_match() {
        const REGISTERED_MESSAGE: u32 = 0xc123;

        assert!(is_taskbar_created_message(
            REGISTERED_MESSAGE,
            REGISTERED_MESSAGE
        ));
        assert!(!is_taskbar_created_message(0, 0));
        assert!(!is_taskbar_created_message(
            REGISTERED_MESSAGE + 1,
            REGISTERED_MESSAGE
        ));
    }
}

unsafe fn append_menu_item(
    menu: windows::Win32::UI::WindowsAndMessaging::HMENU,
    id: u32,
    label: &str,
) {
    let wide = label
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect::<Vec<_>>();
    unsafe {
        let _ = AppendMenuW(menu, MF_STRING, id as usize, PCWSTR(wide.as_ptr()));
    }
}

fn hide_to_tray(hwnd: HWND) {
    hide_hwnd(hwnd);
    // The tray thread can disappear between the close decision and SW_HIDE.
    if TRAY_HWND.load(Ordering::SeqCst) == 0 && !QUIT_REQUESTED.load(Ordering::SeqCst) {
        show_main_window();
    }
}

fn hide_hwnd(hwnd: HWND) {
    HIDDEN_TO_TRAY.store(true, Ordering::SeqCst);
    unsafe {
        let _ = ShowWindowAsync(hwnd, SW_HIDE);
    }
}
