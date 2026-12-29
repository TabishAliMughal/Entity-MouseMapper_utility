//! What the engine and the settings window share: device list, file locations and small Windows queries.

pub mod devices;
pub mod win;

use std::path::PathBuf;

pub const APP_NAME: &str = "Entity Mouse Mapper";
/// Class of the engine's hidden window, so the settings window can find it.
pub const WINDOW_CLASS: &str = "EntityMouseMapper.Engine";
/// Registered window message: pause remapping for `wparam` seconds while buttons are tested.
pub const TEST_MESSAGE: &str = "EntityMouseMapper.ButtonTest";

fn env_dir(name: &str) -> PathBuf {
    std::env::var_os(name).map(PathBuf::from).unwrap_or_default().join(APP_NAME)
}

fn exe_dir() -> PathBuf {
    std::env::current_exe().ok().and_then(|p| p.parent().map(PathBuf::from)).unwrap_or_default()
}

pub fn portable() -> bool {
    exe_dir().join("portable.flag").exists()
}

/// Where only administrators can write: the configuration of the elevated mode.
pub fn admin_dir() -> PathBuf {
    env_dir("ProgramData").join(win::user_sid().unwrap_or_else(|| "unknown".into()))
}

pub fn user_config_path() -> PathBuf {
    if portable() { exe_dir() } else { env_dir("APPDATA") }.join("config.json")
}

/// An engine elevated through UAC reads only what administrators wrote; the settings window edits
/// that file whenever the elevated mode is set up.
pub fn config_path() -> PathBuf {
    let admin = admin_dir().join("config.json");
    if win::elevated_by_uac() || admin.exists() { admin } else { user_config_path() }
}

pub fn log_path() -> PathBuf {
    if portable() { exe_dir() } else { env_dir("LOCALAPPDATA") }.join("engine.log")
}

pub fn installed() -> bool {
    let exe = std::env::current_exe().unwrap_or_default();
    ["ProgramFiles", "ProgramFiles(Arm)"].iter().filter_map(std::env::var_os).any(|root| exe.starts_with(root))
}
