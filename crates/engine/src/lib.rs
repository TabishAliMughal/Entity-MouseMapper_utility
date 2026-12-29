//! What the engine and the settings window share: device list, file locations and small Windows queries.

pub mod devices;
pub mod win;

use std::path::{Path, PathBuf};
use std::time::SystemTime;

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

/// Registered window message: read the settings now; answers [`RELOADED`] or [`UNREADABLE`].
pub const RELOAD_MESSAGE: &str = "EntityMouseMapper.Reload";
pub const RELOADED: usize = 1;
pub const UNREADABLE: usize = 2;

/// What changes when the settings file is saved.
pub fn stamp(path: &Path) -> Option<(SystemTime, u64)> {
    std::fs::metadata(path).ok().and_then(|m| Some((m.modified().ok()?, m.len())))
}

pub fn installed() -> bool {
    let exe = std::env::current_exe().unwrap_or_default();
    ["ProgramFiles", "ProgramFiles(Arm)"].iter().filter_map(std::env::var_os).any(|root| exe.starts_with(root))
}

#[cfg(test)]
mod tests {
    use emm_core::config::{Config, Entry};
    use emm_core::{Action, Control};

    /// The engine polls this stamp, so every save from the settings window must change it.
    #[test]
    fn a_save_from_the_settings_window_is_noticed() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/test-reload");
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("config.json");
        let mut config = Config::default();
        config.save(&path, false).unwrap();
        let mut seen = super::stamp(&path);
        for action in ["scroll:up", "scroll:down"] {
            std::thread::sleep(std::time::Duration::from_millis(20));
            let tap = Some(action.parse::<Action>().unwrap());
            config.default.layers[0] = vec![Entry { tap, ..Entry::new("", Control::X1) }];
            config.save(&path, false).unwrap();
            assert_ne!(super::stamp(&path), seen, "{action}");
            seen = super::stamp(&path);
            assert_eq!(Config::load(&path, false).unwrap(), config);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
