//! Small wrappers around Windows queries.

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, LocalFree};
use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows_sys::Win32::Security::{
    GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenElevation, TokenElevationType, TokenElevationTypeFull, TokenUser,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_SWAPBUTTON};

pub fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain([0]).collect()
}

pub fn from_wide(text: &[u16]) -> String {
    let end = text.iter().position(|&c| c == 0).unwrap_or(text.len());
    String::from_utf16_lossy(&text[..end])
}

pub fn buttons_swapped() -> bool {
    // SAFETY: takes no pointers.
    unsafe { GetSystemMetrics(SM_SWAPBUTTON) != 0 }
}

/// A handle closed on drop.
pub struct Handle(pub HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle was opened by us and is closed only here.
        unsafe { CloseHandle(self.0) };
    }
}

fn open_process(pid: u32) -> Option<Handle> {
    // SAFETY: takes no pointers; failure gives a null handle.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    (!handle.is_null()).then(|| Handle(handle))
}

fn token_of(process: HANDLE) -> Option<Handle> {
    let mut token = std::ptr::null_mut();
    // SAFETY: `token` is valid for writes.
    let ok = unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) };
    (ok != 0).then(|| Handle(token))
}

fn token_u32(process: HANDLE, class: i32) -> Option<u32> {
    let token = token_of(process)?;
    let (mut value, mut size) = (0_u32, 0_u32);
    // SAFETY: both classes asked for here write one u32, which is the size offered.
    let ok = unsafe { GetTokenInformation(token.0, class, (&raw mut value).cast(), 4, &mut size) };
    (ok != 0).then_some(value)
}

fn current() -> HANDLE {
    // SAFETY: returns a pseudo handle that needs no closing.
    unsafe { GetCurrentProcess() }
}

/// Running as administrator through a UAC split token. False when UAC is off.
pub fn elevated_by_uac() -> bool {
    token_u32(current(), TokenElevationType) == Some(TokenElevationTypeFull as u32)
}

/// Whether a process has more rights than a normal one, so we cannot inject into it.
/// A process we may not even look at counts as such.
pub fn process_elevated(pid: u32) -> bool {
    match open_process(pid) {
        Some(p) => token_u32(p.0, TokenElevation).is_none_or(|v| v != 0),
        None => pid != 0,
    }
}

/// File name of the executable of a process.
pub fn process_name(pid: u32) -> Option<String> {
    let path = process_path(pid)?;
    Some(path.rsplit('\\').next().unwrap_or(&path).to_owned())
}

/// Full path of the executable of a process.
pub fn process_path(pid: u32) -> Option<String> {
    let process = open_process(pid)?;
    let mut path = [0_u16; 520];
    let mut length = path.len() as u32;
    // SAFETY: `path` holds the `length` characters offered.
    let ok = unsafe { QueryFullProcessImageNameW(process.0, 0, path.as_mut_ptr(), &mut length) };
    let path = from_wide(&path[..length.min(520) as usize]);
    (ok != 0).then_some(path)
}

pub fn user_sid() -> Option<String> {
    let token = token_of(current())?;
    let mut buffer = [0_u64; 32];
    let mut size = 0;
    // SAFETY: `buffer` is aligned and holds the number of bytes offered.
    let ok = unsafe {
        GetTokenInformation(token.0, TokenUser, buffer.as_mut_ptr().cast(), size_of_val(&buffer) as u32, &mut size)
    };
    if ok == 0 {
        return None;
    }
    // SAFETY: on success the buffer starts with a TOKEN_USER whose SID points into the same buffer.
    let sid = unsafe { (*buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid };
    let mut text = std::ptr::null_mut();
    // SAFETY: `sid` is valid while `buffer` lives; `text` receives memory to free with LocalFree.
    if unsafe { ConvertSidToStringSidW(sid, &mut text) } == 0 {
        return None;
    }
    // SAFETY: `text` is a NUL terminated string returned by the call above.
    let length = (0..).take_while(|&i| unsafe { *text.add(i) } != 0).count();
    // SAFETY: `length` characters were just read from `text`.
    let result = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(text, length) });
    // SAFETY: allocated by ConvertSidToStringSidW and not used afterwards.
    unsafe { LocalFree(text.cast()) };
    Some(result)
}
