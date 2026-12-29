//! The main thread: hidden window, Raw Input, session and power notices, hotkeys, foreground
//! tracking, configuration reload and the tray icon.

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::mpsc::SyncSender;
use std::time::SystemTime;

use emm_core::config::{Config, Window, hotkey};
use emm_engine::devices::{self, Mouse};
use emm_engine::win::{buttons_swapped, elevated_by_uac, from_wide, process_elevated, process_name, wide};
use emm_engine::{APP_NAME, RELOAD_MESSAGE, RELOADED, TEST_MESSAGE, UNREADABLE, WINDOW_CLASS, config_path, stamp};
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};
use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::RemoteDesktop::{NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification};
use windows_sys::Win32::System::SystemInformation::GetTickCount64;
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey};
use windows_sys::Win32::UI::Input::{
    GetRawInputData, HRAWINPUT, RAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER, RID_INPUT, RIDEV_DEVNOTIFY, RIDEV_INPUTSINK,
    RegisterRawInputDevices,
};
use windows_sys::Win32::UI::Shell::{QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, EVENT_SYSTEM_DESKTOPSWITCH, GA_ROOT, GWL_STYLE, GetAncestor,
    GetClassNameW, GetCursorPos, GetForegroundWindow, GetMessageW, GetWindowLongW, GetWindowRect, GetWindowTextW,
    GetWindowThreadProcessId, IsZoomed, MB_ICONWARNING, MSG, MessageBoxW, PostQuitMessage, RegisterClassW,
    RegisterWindowMessageW, SetTimer, TranslateMessage, WINEVENT_OUTOFCONTEXT, WM_CLOSE, WM_DESTROY, WM_ENDSESSION,
    WM_HOTKEY, WM_INPUT, WM_INPUT_DEVICE_CHANGE, WM_POWERBROADCAST, WM_QUERYENDSESSION, WM_TIMER, WM_WTSSESSION_CHANGE,
    WNDCLASSW, WS_CAPTION, WindowFromPoint,
};

use crate::hook::{self, Active, DEVICE, Hook, LAST_SEEN};
use crate::inject::{self, Msg};
use crate::log;

const TRACK_MS: u32 = 50;
const PANIC: i32 = 1;
/// Hotkey ids 2 to 4 switch layers 2 to 4.
const FIRST_LAYER: i32 = 2;
const PBT_SUSPEND: usize = 4;
const PBT_RESUME: usize = 0x12;

/// What decides which tables the hook gets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct State {
    profile: Option<usize>,
    blocked: bool,
    elevated_target: bool,
}

struct App {
    window: HWND,
    hook: Hook,
    queue: SyncSender<Msg>,
    config: Config,
    path: PathBuf,
    stamp: Option<(SystemTime, u64)>,
    broken: bool,
    mice: Vec<Mouse>,
    state: State,
    paused: bool,
    test_until: u64,
    test_message: u32,
    reload_message: u32,
    /// Hook loss: when Raw Input last saw the mouse, and when we asked the hook to show itself.
    raw_seen: u64,
    pinged: u64,
    ticks: u32,
    /// Buttons already written to the log.
    logged: [usize; 2],
    tray: Option<(TrayIcon, CheckMenuItem, MenuItem, MenuItem)>,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

fn now() -> u64 {
    // SAFETY: takes no arguments.
    unsafe { GetTickCount64() }
}

fn window_info(window: HWND) -> (Window, u32) {
    let mut pid = 0;
    let mut class = [0_u16; 256];
    let mut title = [0_u16; 256];
    // SAFETY: each buffer holds the number of characters offered; a stale window yields nothing.
    unsafe {
        GetWindowThreadProcessId(window, &mut pid);
        GetClassNameW(window, class.as_mut_ptr(), class.len() as i32);
        GetWindowTextW(window, title.as_mut_ptr(), title.len() as i32);
    }
    let info =
        Window { process: process_name(pid).unwrap_or_default(), class: from_wide(&class), title: from_wide(&title) };
    (info, pid)
}

fn under_pointer() -> HWND {
    let mut at = POINT { x: 0, y: 0 };
    // SAFETY: `at` is valid for writes; the other two calls take values.
    unsafe {
        GetCursorPos(&mut at);
        GetAncestor(WindowFromPoint(at), GA_ROOT)
    }
}

/// A window covering its whole monitor, other than the desktop, or an exclusive Direct3D one.
fn full_screen(window: HWND, class: &str) -> bool {
    let mut exclusive = 0;
    // SAFETY: `exclusive` is valid for writes.
    if unsafe { SHQueryUserNotificationState(&mut exclusive) } == 0 && exclusive == QUNS_RUNNING_D3D_FULL_SCREEN {
        return true;
    }
    // A maximised window with a title bar covers the monitor too when the taskbar hides itself.
    // SAFETY: both calls take a window handle and tolerate a stale one.
    let maximised =
        unsafe { IsZoomed(window) != 0 && GetWindowLongW(window, GWL_STYLE) as u32 & WS_CAPTION == WS_CAPTION };
    if window.is_null() || maximised || matches!(class, "Progman" | "WorkerW") {
        return false;
    }
    let mut rect = RECT::default();
    let mut monitor = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    // SAFETY: both structures are valid for writes and `cbSize` is set.
    let ok = unsafe {
        GetWindowRect(window, &mut rect) != 0
            && GetMonitorInfoW(MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST), &mut monitor) != 0
    };
    let m = monitor.rcMonitor;
    ok && rect.left <= m.left && rect.top <= m.top && rect.right >= m.right && rect.bottom >= m.bottom
}

fn running(name: &str) -> bool {
    // SAFETY: takes no pointers.
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snapshot == windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE {
        return false;
    }
    let snapshot = emm_engine::win::Handle(snapshot);
    let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
    // SAFETY: `entry` has its size set and is valid for writes.
    let mut more = unsafe { Process32FirstW(snapshot.0, &mut entry) };
    while more != 0 {
        if from_wide(&entry.szExeFile).eq_ignore_ascii_case(name) {
            return true;
        }
        // SAFETY: as above.
        more = unsafe { Process32NextW(snapshot.0, &mut entry) };
    }
    false
}

impl App {
    fn load(&mut self) {
        self.stamp = stamp(&self.path);
        match Config::load(&self.path, buttons_swapped()) {
            Ok(config) => (self.config, self.broken) = (config, false),
            Err(e) => {
                // The file stays on disk; we do nothing until it is fixed.
                log::write(&format!("configuration not read: {e}"));
                (self.config, self.broken) = (Config::default(), true);
            }
        }
        log::write(&format!(
            "settings: {} ({})",
            self.path.display(),
            if self.config.is_unmapped() { "no button is mapped" } else { "buttons mapped" }
        ));
        self.hotkeys();
        self.hook.release_all();
        self.publish();
        self.tooltip();
    }

    fn hotkeys(&self) {
        let s = &self.config.settings;
        let keys = std::iter::once(&s.panic_hotkey).chain(&s.layer_hotkeys);
        for (id, text) in (PANIC..).zip(keys) {
            // SAFETY: registers and unregisters ids of our own window.
            unsafe { UnregisterHotKey(self.window, id) };
            if let Ok((modifiers, key)) = hotkey(text)
                // SAFETY: as above.
                && unsafe { RegisterHotKey(self.window, id, modifiers, u32::from(key)) } == 0
            {
                log::write(&format!("hotkey {text} is taken by another program"));
            }
        }
    }

    fn publish(&self) {
        let profile = self.config.profile(self.state.profile);
        let tables = if self.state.blocked || profile.do_nothing {
            Vec::new()
        } else {
            std::iter::once("")
                .chain(self.mice.iter().map(|m| m.id.as_str()))
                .map(|device| self.config.table(self.state.profile, device))
                .collect()
        };
        self.hook.set(Active { tables, settings: self.config.settings.clone() });
    }

    /// Looks at the focused window and the one under the pointer.
    fn track(&mut self) {
        // SAFETY: takes no arguments.
        let focused = unsafe { GetForegroundWindow() };
        let under = under_pointer();
        let (focus, focus_pid) = window_info(focused);
        let (below, below_pid) = if under == focused { (focus.clone(), focus_pid) } else { window_info(under) };
        let index = self.config.select(&focus, &below);
        let elevated_target = !elevated_by_uac() && (process_elevated(focus_pid) || process_elevated(below_pid));
        let full = self.config.settings.full_screen_pass
            && !self.config.profile(index).full_screen
            && full_screen(focused, &focus.class);
        let state = State {
            profile: index,
            blocked: self.paused || self.test_until > now() || full || elevated_target,
            elevated_target,
        };
        if state == self.state {
            return;
        }
        let was = std::mem::replace(&mut self.state, state);
        self.publish();
        if state.elevated_target && !was.elevated_target {
            self.hook.release_all();
        } else if was.elevated_target && !state.elevated_target {
            let _ = self.queue.try_send(Msg::Resend);
        }
    }

    /// Raw Input saw the mouse but the hook did not: ask with a move by nothing, then reinstall.
    /// Nothing is injected while the mouse is idle, so the screen can still lock.
    fn check_hook(&mut self) {
        let (time, seen) = (now(), LAST_SEEN.load(Ordering::Relaxed));
        if self.pinged != 0 {
            if seen >= self.pinged {
                self.pinged = 0;
            } else if time - self.pinged > 500 {
                log::write("the mouse hook was lost; installing it again");
                self.hook.reinstall();
                (self.pinged, self.raw_seen) = (0, 0);
            }
        } else if self.raw_seen > seen + 500 && !self.state.elevated_target {
            self.pinged = time;
            let _ = self.queue.try_send(Msg::Ping);
        }
    }

    fn tick(&mut self) {
        self.ticks = self.ticks.wrapping_add(1);
        if self.ticks.is_multiple_of(10) {
            // The elevated mode may have been set up or removed meanwhile.
            let path = config_path();
            if stamp(&path) != self.stamp || path != self.path {
                self.path = path;
                self.load();
            }
        }
        self.track();
        self.check_hook();
        for line in hook::new_presses(&mut self.logged) {
            log::write(&line);
        }
    }

    fn raw_input(&mut self, handle: HRAWINPUT) {
        let mut raw = RAWINPUT::default();
        let mut size = size_of::<RAWINPUT>() as u32;
        // SAFETY: `raw` holds the `size` bytes offered; a mouse report fits.
        let got = unsafe {
            GetRawInputData(handle, RID_INPUT, (&raw mut raw).cast(), &mut size, size_of::<RAWINPUTHEADER>() as u32)
        };
        if got == u32::MAX || raw.header.hDevice.is_null() {
            return;
        }
        self.raw_seen = now();
        let device = raw.header.hDevice as isize;
        if let Some(index) = self.mice.iter().position(|m| m.handle == device) {
            DEVICE.store(index + 1, Ordering::Relaxed);
        }
    }

    fn devices_changed(&mut self) {
        self.mice = devices::list();
        DEVICE.store(0, Ordering::Relaxed);
        self.publish();
    }

    fn tooltip(&self) {
        let Some((tray, ..)) = &self.tray else { return };
        let note = if self.broken {
            " - settings file not readable, not remapping"
        } else if self.paused {
            " - paused"
        } else if running("XMouseButtonControl.exe") {
            " - X-Mouse Button Control is also running"
        } else {
            ""
        };
        let _ = tray.set_tooltip(Some(format!("{APP_NAME}{note}")));
    }

    fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
        if let Some((_, check, ..)) = &self.tray {
            check.set_checked(paused);
        }
        if paused {
            self.hook.release_all();
        }
        self.track();
        self.tooltip();
    }
}

fn open_settings() {
    let ui = std::env::current_exe().ok().map(|p| p.with_file_name("emm-ui.exe"));
    if let Some(ui) = ui
        && std::process::Command::new(ui).spawn().is_err()
    {
        log::write("the settings window could not be started");
    }
}

/// A plain mouse outline, so no image file is needed.
fn icon() -> Option<Icon> {
    let mut pixels = Vec::with_capacity(32 * 32 * 4);
    for y in 0..32_i32 {
        for x in 0..32_i32 {
            let (dx, dy) = ((x - 16) * 3, (y - 16) * 2);
            let body = dx * dx + dy * dy <= 28 * 28;
            let line = body && ((y < 14 && (x - 16).abs() <= 1) || (y == 14));
            pixels.extend_from_slice(if line {
                &[255, 255, 255, 255]
            } else if body {
                &[0, 120, 212, 255]
            } else {
                &[0; 4]
            });
        }
    }
    Icon::from_rgba(pixels, 32, 32).ok()
}

fn tray() -> Option<(TrayIcon, CheckMenuItem, MenuItem, MenuItem)> {
    let settings = MenuItem::new("Settings", true, None);
    let pause = CheckMenuItem::new("Pause", true, false, None);
    let exit = MenuItem::new("Exit", true, None);
    let menu = Menu::new();
    menu.append_items(&[&settings, &pause, &exit]).ok()?;
    let tray =
        TrayIconBuilder::new().with_menu(Box::new(menu)).with_tooltip(APP_NAME).with_icon(icon()?).build().ok()?;
    Some((tray, pause, settings, exit))
}

fn menu_events() {
    while let Ok(event) = MenuEvent::receiver().try_recv() {
        let mut settings = false;
        APP.with_borrow_mut(|app| {
            let Some(app) = app else { return };
            let Some((_, pause, open, exit)) = &app.tray else { return };
            if event.id == *pause.id() {
                let checked = pause.is_checked();
                app.set_paused(checked);
            } else if event.id == *open.id() {
                settings = true;
            } else if event.id == *exit.id() {
                // SAFETY: ends this thread's message loop.
                unsafe { PostQuitMessage(0) };
            }
        });
        if settings {
            open_settings();
        }
    }
}

unsafe extern "system" fn window_proc(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let reloaded = APP.with(|app| {
        let mut app = app.try_borrow_mut().ok()?;
        let app = app.as_mut().filter(|a| a.reload_message != 0 && a.reload_message == message)?;
        app.path = config_path();
        app.load();
        Some(if app.broken { UNREADABLE } else { RELOADED })
    });
    if let Some(answer) = reloaded {
        return answer as LRESULT;
    }
    let handled = APP.with(|app| {
        // Messages that arrive while we are already inside are left to Windows.
        let Ok(mut app) = app.try_borrow_mut() else { return false };
        let Some(app) = app.as_mut() else { return false };
        match message {
            WM_TIMER => app.tick(),
            WM_INPUT => app.raw_input(lparam as HRAWINPUT),
            WM_INPUT_DEVICE_CHANGE => {
                app.hook.release_all();
                app.devices_changed();
            }
            WM_WTSSESSION_CHANGE | WM_QUERYENDSESSION | WM_ENDSESSION => app.hook.release_all(),
            WM_POWERBROADCAST if wparam == PBT_SUSPEND => app.hook.release_all(),
            WM_POWERBROADCAST if wparam == PBT_RESUME => app.hook.reinstall(),
            WM_HOTKEY if wparam as i32 == PANIC => {
                app.hook.release_all();
                app.set_paused(true);
                log::write("panic hotkey: released everything and paused");
            }
            WM_HOTKEY => app.hook.toggle_layer((wparam as i32 - FIRST_LAYER + 1) as usize),
            // SAFETY: ends this thread's message loop.
            WM_CLOSE | WM_DESTROY => unsafe { PostQuitMessage(0) },
            m if m == app.test_message && m != 0 => {
                app.test_until = if wparam == 0 { 0 } else { now() + 1000 * wparam.min(60) as u64 };
                if wparam != 0 {
                    app.hook.release_all();
                }
                app.track();
            }
            _ => return false,
        }
        true
    });
    // Raw Input and end-of-session messages still need the default handling.
    if handled && !matches!(message, WM_INPUT | WM_QUERYENDSESSION) {
        return 0;
    }
    // SAFETY: passes on the arguments we were given.
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

unsafe extern "system" fn desktop_switched(_: HWINEVENTHOOK, _: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {
    APP.with(|app| {
        if let Ok(app) = app.try_borrow()
            && let Some(app) = app.as_ref()
        {
            app.hook.release_all();
        }
    });
}

fn create_window() -> Result<HWND, String> {
    let class = wide(WINDOW_CLASS);
    // SAFETY: the class name outlives registration and creation; the procedure has the right
    // signature. A normal hidden window, because message-only ones get no power broadcasts.
    let window = unsafe {
        let instance = GetModuleHandleW(std::ptr::null());
        let definition = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            lpszClassName: class.as_ptr(),
            ..Default::default()
        };
        RegisterClassW(&definition);
        CreateWindowExW(
            0,
            class.as_ptr(),
            class.as_ptr(),
            0,
            0,
            0,
            0,
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            instance,
            std::ptr::null(),
        )
    };
    if window.is_null() {
        return Err("no window".into());
    }
    Ok(window)
}

fn register(window: HWND) {
    let device =
        RAWINPUTDEVICE { usUsagePage: 1, usUsage: 2, dwFlags: RIDEV_INPUTSINK | RIDEV_DEVNOTIFY, hwndTarget: window };
    // SAFETY: one device description of the size passed; the rest registers our own window.
    unsafe {
        if RegisterRawInputDevices(&device, 1, size_of::<RAWINPUTDEVICE>() as u32) == 0 {
            log::write("Raw Input is not available: devices and hook loss are not watched");
        }
        WTSRegisterSessionNotification(window, NOTIFY_FOR_THIS_SESSION);
        SetWinEventHook(
            EVENT_SYSTEM_DESKTOPSWITCH,
            EVENT_SYSTEM_DESKTOPSWITCH,
            std::ptr::null_mut(),
            Some(desktop_switched),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        );
    }
}

/// Started from inside the zip, only this file is unpacked and there is no way to set anything up.
fn incomplete_folder() -> bool {
    let ui = std::env::current_exe().ok().map(|p| p.with_file_name("emm-ui.exe"));
    if cfg!(debug_assertions) || ui.is_some_and(|p| p.exists()) {
        return false;
    }
    let text = wide(
        "emm-ui.exe is not in the same folder.\n\nExtract the whole zip to a folder first, then start the program from there.",
    );
    // SAFETY: both strings end in NUL and outlive the call.
    unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), wide(APP_NAME).as_ptr(), MB_ICONWARNING) };
    true
}

pub fn run() -> Result<(), String> {
    if incomplete_folder() {
        return Err("emm-ui.exe is missing beside the engine; not started".into());
    }
    let name = wide(r"Local\EntityMouseMapper.Engine");
    // SAFETY: the name ends in NUL. The mutex lives as long as the process.
    let (mutex, error) = unsafe { (CreateMutexW(std::ptr::null(), 0, name.as_ptr()), GetLastError()) };
    if mutex.is_null() || error == ERROR_ALREADY_EXISTS {
        open_settings();
        return Ok(());
    }
    let window = create_window()?;
    let (queue, injector) = inject::start();
    let hook = Hook::start(queue.clone(), Active::default(), false)?;
    // SAFETY: the string ends in NUL.
    let test_message = unsafe { RegisterWindowMessageW(wide(TEST_MESSAGE).as_ptr()) };
    let mut app = App {
        window,
        hook,
        queue: queue.clone(),
        config: Config::default(),
        path: config_path(),
        stamp: None,
        broken: false,
        mice: devices::list(),
        state: State::default(),
        paused: false,
        test_until: 0,
        test_message,
        // SAFETY: the string ends in NUL.
        reload_message: unsafe { RegisterWindowMessageW(wide(RELOAD_MESSAGE).as_ptr()) },
        raw_seen: 0,
        pinged: 0,
        ticks: 0,
        logged: [0; 2],
        tray: tray(),
    };
    app.load();
    // A tray icon alone is easy to miss, and with nothing mapped the mouse behaves as before.
    if app.config.is_unmapped() {
        open_settings();
    }
    register(window);
    APP.set(Some(app));
    log::write(concat!("started ", env!("CARGO_PKG_VERSION")));
    // SAFETY: a timer of our window; its messages arrive in the loop below.
    unsafe { SetTimer(window, 1, TRACK_MS, None) };
    let mut message = MSG::default();
    // SAFETY: `message` is valid for writes and filled before it is used.
    while unsafe { GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) } > 0 {
        // SAFETY: as above.
        unsafe {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        menu_events();
    }
    if let Some(app) = APP.take() {
        app.hook.stop();
    }
    let _ = queue.send(Msg::Quit);
    let _ = injector.join();
    log::write("stopped");
    Ok(())
}
