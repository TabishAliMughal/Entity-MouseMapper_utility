//! The configuration file: shape, validation, profile matching and the tables the mapper reads.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::action::{Action, Control, Key, Kind, chord};

pub const VERSION: u32 = 1;
const MAX_BYTES: u64 = 1 << 20;
pub const LAYERS: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub panic_hotkey: String,
    /// Hotkeys that switch layers 2 to 4 on and off; empty for none.
    pub layer_hotkeys: [String; 3],
    pub tap_hold_ms: u32,
    /// Nothing we hold down stays down longer than this.
    pub hold_cap_ms: u32,
    pub invert_vertical: bool,
    pub invert_horizontal: bool,
    /// Wheel notches produced per notch turned.
    pub scroll_speed: u32,
    pub full_screen_pass: bool,
    pub remap_injected: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            panic_hotkey: "Ctrl+Alt+Shift+Pause".into(),
            layer_hotkeys: Default::default(),
            tap_hold_ms: 300,
            hold_cap_ms: 60_000,
            invert_vertical: false,
            invert_horizontal: false,
            scroll_speed: 1,
            full_screen_pass: true,
            remap_injected: false,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Device {
    /// `VVVV:PPPP`
    pub id: String,
    pub name: String,
    /// Controls seen in the button test that Windows did not report.
    pub learned: Vec<Control>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    /// Empty for all mice.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub device: String,
    pub control: Control,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tap: Option<Action>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hold: Option<Action>,
    /// Another control pressed while this one is down.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub chords: Vec<(Control, Action)>,
    /// Moving the mouse while this button is down scrolls.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub move_scroll: bool,
}

impl Entry {
    pub fn new(device: &str, control: Control) -> Self {
        Self { device: device.into(), control, tap: None, hold: None, chords: Vec::new(), move_scroll: false }
    }

    pub fn is_empty(&self) -> bool {
        self.tap.is_none() && self.hold.is_none() && self.chords.is_empty() && !self.move_scroll
    }

    /// The action is only known on release.
    pub fn is_deferred(&self) -> bool {
        self.hold.is_some() || !self.chords.is_empty() || self.move_scroll
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Profile {
    pub name: String,
    /// Executable name, window class and title; `*` matches anything, empty is not checked.
    pub process: String,
    pub class: String,
    pub title: String,
    /// Follow the focused window instead of the window under the pointer.
    pub follow_focus: bool,
    pub enabled: bool,
    pub do_nothing: bool,
    /// Keep mapping while this app is full screen.
    pub full_screen: bool,
    pub layers: [Vec<Entry>; LAYERS],
}

impl Default for Profile {
    fn default() -> Self {
        Self {
            name: String::new(),
            process: String::new(),
            class: String::new(),
            title: String::new(),
            follow_focus: false,
            enabled: true,
            do_nothing: false,
            full_screen: false,
            layers: Default::default(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Window {
    pub process: String,
    pub class: String,
    pub title: String,
}

/// Case-insensitive match where `*` stands for any run of characters.
pub fn wildcard(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    let t: Vec<char> = text.to_lowercase().chars().collect();
    let (mut i, mut j, mut star, mut mark) = (0, 0, None, 0);
    while j < t.len() {
        if i < p.len() && p[i] == '*' {
            (star, mark) = (Some(i), j);
            i += 1;
        } else if i < p.len() && p[i] == t[j] {
            (i, j) = (i + 1, j + 1);
        } else if let Some(s) = star {
            mark += 1;
            (i, j) = (s + 1, mark);
        } else {
            return false;
        }
    }
    p[i..].iter().all(|&c| c == '*')
}

impl Profile {
    /// Whether some mouse has its own entry for this control, which wins over the one for all mice.
    pub fn has_own(&self, layer: usize, control: Control) -> bool {
        self.layers[layer].iter().any(|e| e.control == control && !e.device.is_empty())
    }

    /// Makes every mouse follow the entry for all mice again.
    pub fn drop_own(&mut self, layer: usize, control: Control) {
        self.layers[layer].retain(|e| e.control != control || e.device.is_empty());
    }

    pub fn matches(&self, w: &Window) -> bool {
        self.enabled
            && [(&self.process, &w.process), (&self.class, &w.class), (&self.title, &w.title)]
                .iter()
                .all(|(pattern, text)| pattern.is_empty() || wildcard(pattern, text))
    }
}

/// What one device does in one profile: a binding per layer and control, inheritance resolved.
#[derive(Debug, Clone, Default)]
pub struct Table {
    pub layers: [[Option<Arc<Entry>>; 9]; LAYERS],
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub version: u32,
    pub settings: Settings,
    pub devices: Vec<Device>,
    pub default: Profile,
    /// In priority order; the first match wins.
    pub profiles: Vec<Profile>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            version: VERSION,
            settings: Settings::default(),
            devices: Vec::new(),
            default: Profile { name: "Default".into(), ..Profile::default() },
            profiles: Vec::new(),
        }
    }
}

impl Config {
    /// Index into `profiles` of the profile in charge, `None` for Default.
    pub fn select(&self, focused: &Window, under_pointer: &Window) -> Option<usize> {
        self.profiles.iter().position(|p| p.matches(if p.follow_focus { focused } else { under_pointer }))
    }

    pub fn profile(&self, index: Option<usize>) -> &Profile {
        index.and_then(|i| self.profiles.get(i)).unwrap_or(&self.default)
    }

    /// Order of preference: this layer of the app profile, then of Default, then layer 1 of each;
    /// within one, the device's own entry before the one for all mice.
    pub fn table(&self, index: Option<usize>, device: &str) -> Table {
        let mut table = Table::default();
        let app = index.and_then(|i| self.profiles.get(i));
        for (layer, controls) in table.layers.iter_mut().enumerate() {
            for control in Control::ALL {
                let sources = [(app, layer), (Some(&self.default), layer), (app, 0), (Some(&self.default), 0)];
                controls[control.index()] = sources.iter().find_map(|&(profile, layer)| {
                    let entries = &profile?.layers[layer];
                    [device, ""].iter().find_map(|d| {
                        entries
                            .iter()
                            .find(|e| e.control == control && e.device == *d && !e.is_empty())
                            .cloned()
                            .map(Arc::new)
                    })
                });
            }
        }
        table
    }

    /// No binding anywhere: the buttons only do something else once scroll or app settings change.
    pub fn is_unmapped(&self) -> bool {
        std::iter::once(&self.default).chain(&self.profiles).all(|p| p.layers.iter().flatten().all(Entry::is_empty))
    }

    /// Targets this configuration can start, to show before importing it.
    pub fn runs(&self) -> Vec<String> {
        std::iter::once(&self.default)
            .chain(&self.profiles)
            .flat_map(|p| p.layers.iter().flatten())
            .flat_map(|e| e.tap.iter().chain(&e.hold).chain(e.chords.iter().map(|(_, a)| a)))
            .filter(|a| matches!(a.kind, Kind::Run { .. }))
            .map(Action::to_string)
            .collect()
    }

    /// `swapped`: the Windows "swap primary and secondary buttons" setting.
    pub fn validate(&self, swapped: bool) -> Result<(), String> {
        if self.version != VERSION {
            return Err(format!("unknown configuration version {}", self.version));
        }
        let s = &self.settings;
        if !(100..=2000).contains(&s.tap_hold_ms) || !(1_000..=600_000).contains(&s.hold_cap_ms) {
            return Err("tap-or-hold time is 100 to 2000 ms, the hold limit 1 to 600 seconds".into());
        }
        if !(1..=10).contains(&s.scroll_speed) {
            return Err("scroll speed is 1 to 10".into());
        }
        hotkey(&s.panic_hotkey)?;
        for key in s.layer_hotkeys.iter().filter(|k| !k.is_empty()) {
            hotkey(key)?;
        }
        if let Some(p) = self.profiles.iter().find(|p| p.process.is_empty() && p.class.is_empty() && p.title.is_empty())
        {
            return Err(format!("profile \"{}\" needs a program, window class or title", p.name));
        }
        for profile in std::iter::once(&self.default).chain(&self.profiles) {
            for e in profile.layers.iter().flatten() {
                let held = e.hold.is_some() || e.move_scroll || !e.chords.is_empty();
                if e.control.is_wheel() && (held || e.tap.as_ref().is_some_and(|a| a.kind.needs_hold())) {
                    return Err(format!("{} cannot be held", e.control.label()));
                }
                if e.chords.iter().any(|(c, a)| *c == e.control || a.kind.needs_hold()) {
                    return Err(format!(
                        "{}: a chord needs another control and an action that does not hold",
                        e.control.label()
                    ));
                }
            }
        }
        let primary = if swapped { Control::Right } else { Control::Left };
        let devices = std::iter::once("").chain(self.devices.iter().map(|d| d.id.as_str()));
        for device in devices {
            for index in std::iter::once(None).chain((0..self.profiles.len()).map(Some)) {
                let table = self.table(index, device);
                let clicks = |a: &Option<Action>| a.as_ref().is_some_and(|a| a.kind == Kind::Click(primary));
                let left = Control::ALL.iter().any(|&c| match &table.layers[0][c.index()] {
                    // An unmapped button keeps its own click, also as the tap of a gesture.
                    Some(e) => clicks(&e.tap) || (c == primary && e.tap.is_none()),
                    None => c == primary,
                });
                if !left {
                    return Err(format!("\"{}\" would leave no control that left-clicks", self.profile(index).name));
                }
            }
        }
        Ok(())
    }

    pub fn parse(text: &str, swapped: bool) -> Result<Self, String> {
        let config: Self = serde_json::from_str(text).map_err(|e| e.to_string())?;
        config.validate(swapped)?;
        Ok(config)
    }

    /// A missing file is the empty configuration.
    pub fn load(path: &Path, swapped: bool) -> Result<Self, String> {
        match fs::metadata(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.to_string()),
            Ok(m) if m.len() > MAX_BYTES => Err("the configuration file is too large".into()),
            Ok(_) => Self::parse(&fs::read_to_string(path).map_err(|e| e.to_string())?, swapped),
        }
    }

    /// Writes beside the file and renames over it, keeping the previous one as `.bak`.
    pub fn save(&self, path: &Path, swapped: bool) -> Result<(), String> {
        self.validate(swapped)?;
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        if text.len() as u64 > MAX_BYTES {
            return Err("the configuration is too large".into());
        }
        let write = || -> io::Result<()> {
            if let Some(dir) = path.parent() {
                fs::create_dir_all(dir)?;
            }
            let new = with_suffix(path, ".new");
            fs::write(&new, text)?;
            if path.exists() {
                fs::copy(path, with_suffix(path, ".bak"))?;
            }
            fs::rename(&new, path)
        };
        write().map_err(|e| e.to_string())
    }
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    name.into()
}

/// Modifier bits as `RegisterHotKey` takes them (Alt 1, Ctrl 2, Shift 4, Win 8) and the key.
pub fn hotkey(text: &str) -> Result<(u32, u16), String> {
    let mut modifiers = 0;
    let mut main = None;
    for key in chord(text)? {
        let Key::Vk(code) = key else { continue };
        match code {
            0x12 => modifiers |= 1,
            0x11 => modifiers |= 2,
            0x10 => modifiers |= 4,
            0x5B => modifiers |= 8,
            _ if main.is_none() => main = Some(code),
            _ => return Err(format!("\"{text}\" has more than one key")),
        }
    }
    match main {
        Some(code) if modifiers != 0 => Ok((modifiers, code)),
        _ => Err(format!("\"{text}\" needs a modifier and a key")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(device: &str, control: Control, tap: &str) -> Entry {
        Entry { tap: Some(tap.parse().unwrap()), ..Entry::new(device, control) }
    }

    fn app(process: &str, entries: Vec<Entry>) -> Profile {
        Profile {
            name: process.into(),
            process: process.into(),
            layers: [entries, vec![], vec![], vec![]],
            ..Profile::default()
        }
    }

    #[test]
    fn wildcards() {
        assert!(wildcard("*.exe", "Code.EXE"));
        assert!(wildcard("*- Visual*Code", "a.rs - Visual Studio Code"));
        assert!(wildcard("chrome.exe", "chrome.exe"));
        assert!(!wildcard("chrome", "chrome.exe"));
        assert!(!wildcard("a*b", "acbd"));
    }

    #[test]
    fn matching_order_and_focus() {
        let mut c = Config { profiles: vec![app("a.exe", vec![]), app("*.exe", vec![])], ..Config::default() };
        c.profiles[0].follow_focus = true;
        let w = |p: &str| Window { process: p.into(), ..Window::default() };
        assert_eq!(c.select(&w("a.exe"), &w("b.exe")), Some(0));
        assert_eq!(c.select(&w("b.exe"), &w("a.exe")), Some(1));
        assert_eq!(c.select(&w("x"), &w("y")), None);
        let titled = Profile { class: "Notepad".into(), title: "*.txt - *".into(), ..Profile::default() };
        let other = Window { process: String::new(), class: "notepad".into(), title: "a.txt - Notepad".into() };
        assert!(titled.matches(&other));
        assert!(!titled.matches(&Window { title: "Untitled".into(), ..other }));
        c.profiles[1].enabled = false;
        assert_eq!(c.select(&w("b.exe"), &w("a.exe")), None);
    }

    #[test]
    fn tables_inherit_by_profile_layer_and_device() {
        let mut c = Config::default();
        c.default.layers[0] = vec![entry("", Control::X1, "copy"), entry("1:2", Control::X1, "cut")];
        c.default.layers[1] = vec![entry("", Control::X2, "undo")];
        c.profiles = vec![app("a", vec![entry("", Control::Middle, "paste")])];
        let tap = |t: &Table, l: usize, c: Control| {
            t.layers[l][c.index()].as_ref().map(|e| e.tap.as_ref().unwrap().to_string())
        };
        let all = c.table(Some(0), "");
        assert_eq!(tap(&all, 0, Control::X1).as_deref(), Some("copy"));
        assert_eq!(tap(&all, 0, Control::Middle).as_deref(), Some("paste"));
        assert_eq!(tap(&all, 1, Control::X2).as_deref(), Some("undo"));
        assert_eq!(tap(&all, 2, Control::Middle).as_deref(), Some("paste"));
        assert_eq!(tap(&all, 0, Control::X2), None);
        assert_eq!(tap(&c.table(None, "1:2"), 0, Control::X1).as_deref(), Some("cut"));
    }

    #[test]
    fn unmapped_until_something_is_bound() {
        let mut c = Config { profiles: vec![app("a", vec![])], ..Config::default() };
        c.default.layers[0] = vec![Entry::new("", Control::X1)];
        assert!(c.is_unmapped());
        c.profiles[0].layers[2] = vec![entry("", Control::X1, "copy")];
        assert!(!c.is_unmapped());
    }

    #[test]
    fn a_mouse_of_its_own_hides_changes_for_all_mice_until_dropped() {
        let mut c = Config::default();
        c.default.layers[0] = vec![entry("", Control::X1, "copy"), entry("1:2", Control::X1, "cut")];
        let tap = |c: &Config| c.table(None, "1:2").layers[0][Control::X1.index()].as_ref().unwrap().tap.clone();
        assert!(c.default.has_own(0, Control::X1));
        assert_eq!(tap(&c), "cut".parse().ok());
        c.default.drop_own(0, Control::X1);
        assert!(!c.default.has_own(0, Control::X1));
        assert_eq!(tap(&c), "copy".parse().ok());
    }

    #[test]
    fn left_click_is_never_lost() {
        let mut c = Config::default();
        c.default.layers[0] = vec![entry("", Control::Left, "disable")];
        assert!(c.validate(false).is_err());
        assert!(c.validate(true).is_ok());
        c.default.layers[0].push(entry("", Control::X1, "click:left"));
        assert!(c.validate(false).is_ok());
        c.profiles = vec![app("a", vec![entry("", Control::X1, "disable")])];
        assert!(c.validate(false).is_err());
    }

    #[test]
    fn bad_bindings_are_refused() {
        let mut c = Config::default();
        c.default.layers[0] = vec![entry("", Control::WheelUp, "hold:Ctrl")];
        assert!(c.validate(false).is_err());
        c.default.layers[0] =
            vec![Entry { chords: vec![(Control::X1, "copy".parse().unwrap())], ..Entry::new("", Control::X1) }];
        assert!(c.validate(false).is_err());
        c.default.layers[0].clear();
        c.settings.panic_hotkey = "Pause".into();
        assert!(c.validate(false).is_err());
        assert_eq!(hotkey("Ctrl+Alt+Shift+Pause"), Ok((7, 0x13)));
    }

    #[test]
    fn files_round_trip_and_bad_ones_are_refused() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/test-config");
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("config.json");
        assert_eq!(Config::load(&path, false), Ok(Config::default()));
        let mut c = Config::default();
        c.default.layers[0] = vec![entry("", Control::X1, "run:notepad.exe")];
        assert_eq!(c.runs(), ["run:notepad.exe"]);
        c.save(&path, false).unwrap();
        c.save(&path, false).unwrap();
        assert!(with_suffix(&path, ".bak").exists());
        assert_eq!(Config::load(&path, false), Ok(c));
        for bad in ["{", "{\"version\":9}", "{\"nope\":1}"] {
            fs::write(&path, bad).unwrap();
            assert!(Config::load(&path, false).is_err(), "{bad}");
        }
        fs::write(&path, vec![b' '; MAX_BYTES as usize + 1]).unwrap();
        assert!(Config::load(&path, false).is_err());
        fs::remove_dir_all(dir).unwrap();
    }
}
