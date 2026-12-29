//! Runs the whole path (hook, mapping, injector, `SendInput`, hook) without touching the desktop:
//! the hook swallows everything made up here and everything we send back, and leaves real input alone.

use std::time::Duration;

use emm_core::Control;
use emm_core::config::{Config, Entry};
use windows_sys::Win32::UI::Input::{
    GetRawInputData, HRAWINPUT, RAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER, RID_INPUT, RIDEV_INPUTSINK,
    RegisterRawInputDevices,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DispatchMessageW, HWND_MESSAGE, MSG, PM_REMOVE, PeekMessageW, WM_INPUT, WM_MOUSEHWHEEL,
    WM_XBUTTONDOWN, WM_XBUTTONUP,
};

use crate::hook::{Active, Hook, SELFTEST_TAG};
use crate::inject;

const PAIRS: usize = 200;

/// Counts Raw Input button reports for input the hook swallowed (spike S1, injected input only).
fn raw_button_reports() -> usize {
    let mut message = MSG::default();
    let mut count = 0;
    // SAFETY: `message` is valid for writes.
    while unsafe { PeekMessageW(&mut message, std::ptr::null_mut(), 0, 0, PM_REMOVE) } != 0 {
        if message.message == WM_INPUT {
            let mut raw = RAWINPUT::default();
            let mut size = size_of::<RAWINPUT>() as u32;
            // SAFETY: `raw` holds the `size` bytes offered; a mouse report fits.
            let got = unsafe {
                GetRawInputData(
                    message.lParam as HRAWINPUT,
                    RID_INPUT,
                    (&raw mut raw).cast(),
                    &mut size,
                    size_of::<RAWINPUTHEADER>() as u32,
                )
            };
            // SAFETY: only mice are registered, so the mouse member is the one filled in.
            if got != u32::MAX && unsafe { raw.data.mouse.Anonymous.Anonymous.usButtonFlags } != 0 {
                count += 1;
            }
        }
        // SAFETY: `message` was filled by PeekMessageW.
        unsafe { DispatchMessageW(&message) };
    }
    count
}

fn register_raw_input() {
    let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
    // SAFETY: a message-only window of a system class, with a NUL terminated class name.
    let window = unsafe {
        CreateWindowExW(
            0,
            class.as_ptr(),
            std::ptr::null(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null(),
        )
    };
    let device = RAWINPUTDEVICE { usUsagePage: 1, usUsage: 2, dwFlags: RIDEV_INPUTSINK, hwndTarget: window };
    // SAFETY: one device description of the size passed.
    unsafe { RegisterRawInputDevices(&device, 1, size_of::<RAWINPUTDEVICE>() as u32) };
}

fn settle() {
    std::thread::sleep(Duration::from_millis(100));
}

pub fn run() -> Result<(), String> {
    let mut config = Config::default();
    let bind = |control, tap: &str| Entry { tap: tap.parse().ok(), ..Entry::new("", control) };
    config.default.layers[0] = vec![bind(Control::X2, "click:x1"), bind(Control::TiltRight, "scroll:left")];
    let active = Active { tables: vec![config.table(None, "")], settings: config.settings };

    register_raw_input();
    let (queue, injector) = inject::start();
    let hook = Hook::start(queue.clone(), active, true)?;

    // Nothing else is sent unless the hook really sees our input.
    let before = crate::hook::LAST_SEEN.load(std::sync::atomic::Ordering::Relaxed);
    inject::send_ping(SELFTEST_TAG);
    settle();
    if crate::hook::LAST_SEEN.load(std::sync::atomic::Ordering::Relaxed) == before {
        return Err("self test: the hook did not see injected input".into());
    }
    for _ in 0..PAIRS {
        inject::send_button(Control::X2, false, SELFTEST_TAG);
        inject::send_button(Control::X2, true, SELFTEST_TAG);
    }
    settle();
    inject::send_wheel(true, 120, SELFTEST_TAG);
    // Held, then released by release all while the button is still down.
    inject::send_button(Control::X2, false, SELFTEST_TAG);
    settle();
    hook.release_all();
    settle();
    inject::send_button(Control::X2, true, SELFTEST_TAG);
    settle();
    let raw = raw_button_reports();

    let mut trace = hook.stop().ok_or("self test: no trace")?;
    let _ = queue.send(inject::Msg::Quit);
    let _ = injector.join();

    let count = |message| trace.ours.iter().filter(|(m, _)| *m == message).count();
    // Each press and release of button 5 comes back as button 4, the tilt as a tilt the other way.
    let got = (count(WM_XBUTTONDOWN), count(WM_XBUTTONUP), count(WM_MOUSEHWHEEL));
    trace.micros.sort_unstable();
    let p99 = trace.micros.get(trace.micros.len() * 99 / 100).copied().unwrap_or(0);
    let max = trace.micros.last().copied().unwrap_or(0);
    println!("made-up events seen: {}", trace.made_up);
    println!("mapping step: p99 {p99} us, max {max} us");
    println!("Raw Input button reports for swallowed input: {raw}");
    println!("sent back and seen by the hook (down, up, tilt): {got:?}");
    let expected = PAIRS * 2 + 4;
    if trace.made_up < expected || got != (PAIRS + 1, PAIRS + 1, 1) {
        return Err(format!("self test failed: {} of {expected} events seen, {got:?} sent back", trace.made_up));
    }
    println!("self test passed");
    Ok(())
}
