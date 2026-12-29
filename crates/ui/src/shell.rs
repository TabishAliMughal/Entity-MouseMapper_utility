//! Talking to Windows and the engine: windows, elevation, start at logon.

use std::path::{Path, PathBuf};

use emm_engine::win::{process_path, wide};
use emm_engine::{RELOAD_MESSAGE, TEST_MESSAGE, WINDOW_CLASS};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetWindowThreadProcessId, PostMessageW, RegisterWindowMessageW, SMTO_ABORTIFHUNG, SW_SHOWNORMAL,
    SendMessageTimeoutW, WM_CLOSE,
};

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

fn other_folder(engine: &Path, own: &Path) -> Option<PathBuf> {
    let folder = |p: &Path| p.parent().map(|d| d.as_os_str().to_ascii_lowercase());
    (folder(engine) != folder(own)).then(|| engine.parent().map(PathBuf::from))?
}

/// The folder of a running engine that is another copy than the one beside this window.
pub fn foreign_engine() -> Option<PathBuf> {
    let window = engine_window();
    if window.is_null() {
        return None;
    }
    let mut pid = 0;
    // SAFETY: `pid` is valid for writes; a window that is gone leaves it zero.
    unsafe { GetWindowThreadProcessId(window, &mut pid) };
    other_folder(Path::new(&process_path(pid)?), &std::env::current_exe().ok()?)
}

/// Asks the running engine to exit; it releases everything first.
pub fn close_engine() {
    let window = engine_window();
    if !window.is_null() {
        // SAFETY: posting to a window that is gone just fails.
        unsafe { PostMessageW(window, WM_CLOSE, 0, 0) };
    }
}

/// Has the running engine read the settings now. Zero: no answer (an older or elevated engine).
pub fn reload() -> usize {
    let name = wide(RELOAD_MESSAGE);
    let mut answer = 0;
    // SAFETY: the name ends in NUL and `answer` is valid for writes; a window that is gone just fails.
    unsafe {
        let message = RegisterWindowMessageW(name.as_ptr());
        SendMessageTimeoutW(engine_window(), message, 0, 0, SMTO_ABORTIFHUNG, 2000, &mut answer);
    }
    answer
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

#[cfg(test)]
mod tests {
    use std::path::Path;

    #[test]
    fn an_engine_from_another_folder_is_noticed() {
        let own = Path::new(r"D:\app\emm-ui.exe");
        assert_eq!(super::other_folder(Path::new(r"d:\APP\emm-engine.exe"), own), None);
        let other = super::other_folder(Path::new(r"F:\tmp\emm-engine.exe"), own);
        assert_eq!(other.as_deref(), Some(Path::new(r"F:\tmp")));
    }
}
