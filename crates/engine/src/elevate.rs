//! The opt-in administrator mode: a logon task with highest privileges and a configuration only
//! administrators can write. Both are removed again by `remove`.

use std::fs;
use std::path::Path;
use std::process::Command;

use emm_core::config::Config;
use emm_engine::win::{buttons_swapped, elevated_by_uac, user_sid, wide};
use emm_engine::{APP_NAME, WINDOW_CLASS, admin_dir, installed, user_config_path};
use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, PostMessageW, WM_CLOSE};

const ADMINISTRATORS: &str = "*S-1-5-32-544";

fn system32(program: &str) -> Command {
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    Command::new(Path::new(&root).join("System32").join(program))
}

fn run(mut command: Command) -> Result<(), String> {
    let status = command.status().map_err(|e| e.to_string())?;
    if status.success() { Ok(()) } else { Err(format!("{:?} failed with {status}", command.get_program())) }
}

fn task_name(sid: &str) -> String {
    format!("{APP_NAME} ({sid})")
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// Unlike the defaults of `schtasks /Create`, this also runs on battery and is never cut off.
fn task_xml(sid: &str, exe: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <Triggers><LogonTrigger><UserId>{sid}</UserId></LogonTrigger></Triggers>
  <Principals><Principal id="Author"><UserId>{sid}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>HighestAvailable</RunLevel></Principal></Principals>
  <Settings><MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy><DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries><StopIfGoingOnBatteries>false</StopIfGoingOnBatteries><ExecutionTimeLimit>PT0S</ExecutionTimeLimit><Priority>4</Priority></Settings>
  <Actions Context="Author"><Exec><Command>{}</Command></Exec></Actions>
</Task>
"#,
        escape(exe)
    )
}

fn checks() -> Result<String, String> {
    if !elevated_by_uac() {
        return Err("administrator rights are needed".into());
    }
    if !installed() {
        return Err("the administrator mode needs the installed version (under Program Files)".into());
    }
    user_sid().ok_or_else(|| "no user id".into())
}

pub fn install() -> Result<(), String> {
    let sid = checks()?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let dir = admin_dir();
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let parent = dir.parent().ok_or("no folder")?;
    // Whoever made the folder first owns it; take that away before trusting its contents.
    for path in [parent, dir.as_path()] {
        let mut owner = system32("icacls.exe");
        owner.arg(path).args(["/setowner", ADMINISTRATORS]);
        run(owner)?;
    }
    let mut acl = system32("icacls.exe");
    acl.arg(&dir).args(["/inheritance:r", "/grant:r"]);
    for grant in [format!("{ADMINISTRATORS}:(OI)(CI)F"), "*S-1-5-18:(OI)(CI)F".into(), format!("*{sid}:(OI)(CI)R")] {
        acl.arg(grant);
    }
    run(acl)?;
    let config = Config::load(&user_config_path(), buttons_swapped()).unwrap_or_default();
    config.save(&dir.join("config.json"), buttons_swapped())?;
    let xml = dir.join("task.xml");
    let text: Vec<u8> = std::iter::once(0xFEFF)
        .chain(task_xml(&sid, &exe.display().to_string()).encode_utf16())
        .flat_map(u16::to_le_bytes)
        .collect();
    fs::write(&xml, text).map_err(|e| e.to_string())?;
    let mut create = system32("schtasks.exe");
    create.args(["/Create", "/F", "/TN", &task_name(&sid), "/XML"]).arg(&xml);
    run(create)?;
    // Swap the running engine for the elevated one now.
    close_engine();
    let mut start = system32("schtasks.exe");
    start.args(["/Run", "/TN", &task_name(&sid)]);
    run(start)
}

fn close_engine() {
    let class = wide(WINDOW_CLASS);
    // SAFETY: the class name ends in NUL; a window that is gone just makes the post fail.
    unsafe {
        let window = FindWindowW(class.as_ptr(), std::ptr::null());
        if !window.is_null() {
            PostMessageW(window, WM_CLOSE, 0, 0);
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
    }
}

pub fn remove() -> Result<(), String> {
    let sid = checks()?;
    let mut delete = system32("schtasks.exe");
    delete.args(["/Delete", "/F", "/TN", &task_name(&sid)]);
    let task = run(delete);
    close_engine();
    let dir = admin_dir();
    // Keep the mappings: they go back to the user's own file.
    if let Ok(config) = Config::load(&dir.join("config.json"), buttons_swapped()) {
        config.save(&user_config_path(), buttons_swapped())?;
    }
    fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
    task
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_task_has_no_time_or_battery_limit() {
        let xml = super::task_xml("S-1-5-21-1", r"C:\Program Files\A & B\emm-engine.exe");
        assert!(xml.contains("A &amp; B") && xml.contains("PT0S") && xml.contains("HighestAvailable"));
        assert!(xml.contains("<DisallowStartIfOnBatteries>false"));
    }
}
