//! Talking to Windows and the engine: windows, elevation, start at logon.

use emm_engine::win::wide;
use emm_engine::{TEST_MESSAGE, WINDOW_CLASS};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, PostMessageW, RegisterWindowMessageW, SW_SHOWNORMAL};

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE: &str = "EntityMouseMapper";

fn engine_window() -> HWND {
    let class = wide(WINDOW_CLASS);
    // SAFETY: the class name ends in NUL.
    unsafe { FindWindowW(class.as_ptr(), std::ptr::null()) }
}

pub fn engine_running() -> bool {
    !engine_window().is_null()
}

/// Asks the engine to leave the buttons alone for `seconds`; zero ends that.
pub fn test_mode(seconds: usize) {
    let name = wide(TEST_MESSAGE);
    // SAFETY: the name ends in NUL; posting to a window that is gone just fails.
    unsafe {
        let window = engine_window();
        if !window.is_null() {
            PostMessageW(window, RegisterWindowMessageW(name.as_ptr()), seconds, 0);
        }
    }
}

fn execute(verb: &str, program: &std::path::Path, args: &str) -> bool {
    let (verb, program, args) = (wide(verb), wide(program), wide(args));
    // SAFETY: all strings end in NUL and outlive the call.
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            program.as_ptr(),
            args.as_ptr(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    result as usize > 32
}

fn sibling(name: &str) -> std::path::PathBuf {
    std::env::current_exe().unwrap_or_default().with_file_name(name)
}

pub fn start_engine() -> bool {
    execute("open", &sibling("emm-engine.exe"), "")
}

/// Runs the engine once with one UAC prompt to set up or remove the administrator mode.
pub fn elevate_engine(argument: &str) -> bool {
    execute("runas", &sibling("emm-engine.exe"), argument)
}

pub fn restart_elevated() -> bool {
    execute("runas", &std::env::current_exe().unwrap_or_default(), "")
}

pub fn starts_at_logon() -> bool {
    let (key, value) = (wide(RUN_KEY), wide(RUN_VALUE));
    // SAFETY: both strings end in NUL; no data is asked for.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    status == 0
}

/// A value under the user's Run key; turning it off removes it again.
pub fn set_start_at_logon(on: bool) -> bool {
    let (key, value) = (wide(RUN_KEY), wide(RUN_VALUE));
    let command = wide(format!("\"{}\"", sibling("emm-engine.exe").display()));
    // SAFETY: all strings end in NUL; the size is that of `command` in bytes.
    let status = unsafe {
        if on {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                value.as_ptr(),
                REG_SZ,
                command.as_ptr().cast(),
                (command.len() * 2) as u32,
            )
        } else {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), value.as_ptr())
        }
    };
    status == 0
}
