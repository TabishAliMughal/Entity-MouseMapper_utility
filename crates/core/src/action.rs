//! Controls, keys and actions. An action is stored as a short string such as `keys:Ctrl+C`.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Control {
    Left,
    Right,
    Middle,
    X1,
    X2,
    WheelUp,
    WheelDown,
    TiltLeft,
    TiltRight,
}

impl Control {
    pub const ALL: [Control; 9] = [
        Self::Left,
        Self::Right,
        Self::Middle,
        Self::X1,
        Self::X2,
        Self::WheelUp,
        Self::WheelDown,
        Self::TiltLeft,
        Self::TiltRight,
    ];

    pub fn index(self) -> usize {
        self as usize
    }

    /// Wheel and tilt are single impulses with no release.
    pub fn is_wheel(self) -> bool {
        self.index() >= Self::WheelUp.index()
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Left => "Left button",
            Self::Right => "Right button",
            Self::Middle => "Middle button",
            Self::X1 => "Button 4 (back)",
            Self::X2 => "Button 5 (forward)",
            Self::WheelUp => "Wheel up",
            Self::WheelDown => "Wheel down",
            Self::TiltLeft => "Tilt left",
            Self::TiltRight => "Tilt right",
        }
    }
}

/// Something we can hold down: a virtual key or a mouse button.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Key {
    Vk(u16),
    Button(Control),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    Press(Key),
    Release(Key),
    Tap(Vec<Key>),
    Wait(u32),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Action {
    text: String,
    pub kind: Kind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    Disable,
    Click(Control),
    /// Pressed and released at once.
    Keys(Vec<Key>),
    /// Down while the button is down.
    Hold(Vec<Key>),
    /// Down on one press, up on the next.
    Toggle(Vec<Key>),
    Repeat {
        every_ms: u32,
        keys: Vec<Key>,
    },
    Sequence(Vec<Step>),
    /// Program, file, folder or URL, with optional arguments.
    Run {
        target: String,
        args: String,
    },
    Scroll {
        horizontal: bool,
        delta: i32,
    },
    /// Layer 2 to 4 while the button is held.
    Layer(usize),
}

impl Kind {
    /// Needs a button that stays down.
    pub fn needs_hold(&self) -> bool {
        matches!(self, Self::Hold(_) | Self::Repeat { .. } | Self::Layer(_))
    }
}

/// Ready-made actions, all of them keyboard shortcuts.
pub const PRESETS: &[(&str, &str)] = &[
    ("copy", "Ctrl+C"),
    ("cut", "Ctrl+X"),
    ("paste", "Ctrl+V"),
    ("undo", "Ctrl+Z"),
    ("redo", "Ctrl+Y"),
    ("play-pause", "MediaPlayPause"),
    ("next-track", "MediaNext"),
    ("previous-track", "MediaPrevious"),
    ("stop", "MediaStop"),
    ("volume-up", "VolumeUp"),
    ("volume-down", "VolumeDown"),
    ("mute", "VolumeMute"),
    ("browser-back", "BrowserBack"),
    ("browser-forward", "BrowserForward"),
    ("browser-refresh", "BrowserRefresh"),
    ("browser-home", "BrowserHome"),
    ("new-tab", "Ctrl+T"),
    ("close-tab", "Ctrl+W"),
    ("minimize", "Win+Down"),
    ("maximize", "Win+Up"),
    ("close-window", "Alt+F4"),
    ("switch-window", "Alt+Tab"),
    ("task-view", "Win+Tab"),
    ("show-desktop", "Win+D"),
    ("desktop-next", "Ctrl+Win+Right"),
    ("desktop-previous", "Ctrl+Win+Left"),
];

const NAMED: &[(&str, u16)] = &[
    ("Backspace", 0x08),
    ("Tab", 0x09),
    ("Enter", 0x0D),
    ("Shift", 0x10),
    ("Ctrl", 0x11),
    ("Alt", 0x12),
    ("Pause", 0x13),
    ("CapsLock", 0x14),
    ("Esc", 0x1B),
    ("Space", 0x20),
    ("PageUp", 0x21),
    ("PageDown", 0x22),
    ("End", 0x23),
    ("Home", 0x24),
    ("Left", 0x25),
    ("Up", 0x26),
    ("Right", 0x27),
    ("Down", 0x28),
    ("PrintScreen", 0x2C),
    ("Insert", 0x2D),
    ("Delete", 0x2E),
    ("Win", 0x5B),
    ("Apps", 0x5D),
    ("BrowserBack", 0xA6),
    ("BrowserForward", 0xA7),
    ("BrowserRefresh", 0xA8),
    ("BrowserHome", 0xAC),
    ("VolumeMute", 0xAD),
    ("VolumeDown", 0xAE),
    ("VolumeUp", 0xAF),
    ("MediaNext", 0xB0),
    ("MediaPrevious", 0xB1),
    ("MediaStop", 0xB2),
    ("MediaPlayPause", 0xB3),
    (";", 0xBA),
    ("=", 0xBB),
    (",", 0xBC),
    ("-", 0xBD),
    (".", 0xBE),
    ("/", 0xBF),
    ("`", 0xC0),
    ("[", 0xDB),
    ("\\", 0xDC),
    ("]", 0xDD),
    ("'", 0xDE),
];

pub fn vk(name: &str) -> Option<u16> {
    let upper = name.to_ascii_uppercase();
    if let [c @ (b'A'..=b'Z' | b'0'..=b'9')] = upper.as_bytes() {
        return Some(u16::from(*c));
    }
    if let Some(n) = upper.strip_prefix('F').and_then(|n| n.parse::<u16>().ok()) {
        return (1..=24).contains(&n).then(|| 0x6F + n);
    }
    if let Some(n) = upper.strip_prefix("NUM").and_then(|n| n.parse::<u16>().ok()) {
        return (n <= 9).then(|| 0x60 + n);
    }
    NAMED.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|&(_, code)| code)
}

/// `Ctrl+Shift+T` as keys, in pressing order.
pub fn chord(text: &str) -> Result<Vec<Key>, String> {
    text.split('+')
        .map(|part| vk(part.trim()).map(Key::Vk).ok_or_else(|| format!("unknown key \"{}\"", part.trim())))
        .collect()
}

fn button(name: &str) -> Result<Control, String> {
    Control::ALL
        .into_iter()
        .filter(|c| !c.is_wheel())
        .find(|c| format!("{c:?}").eq_ignore_ascii_case(name))
        .ok_or_else(|| format!("unknown button \"{name}\""))
}

/// `+Ctrl c -Ctrl wait:100 Enter`
fn sequence(text: &str) -> Result<Vec<Step>, String> {
    let steps = text
        .split_whitespace()
        .map(|token| {
            Ok(if let Some(ms) = token.strip_prefix("wait:") {
                Step::Wait(ms.parse().ok().filter(|&ms| ms <= 10_000).ok_or("wait is 0 to 10000 ms")?)
            } else if let Some(name) = token.strip_prefix('+') {
                Step::Press(Key::Vk(vk(name).ok_or_else(|| format!("unknown key \"{name}\""))?))
            } else if let Some(name) = token.strip_prefix('-').filter(|n| !n.is_empty()) {
                Step::Release(Key::Vk(vk(name).ok_or_else(|| format!("unknown key \"{name}\""))?))
            } else {
                Step::Tap(chord(token)?)
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    if steps.is_empty() || steps.len() > 100 {
        return Err("a sequence has 1 to 100 steps".into());
    }
    Ok(steps)
}

impl FromStr for Action {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let (word, rest) = text.split_once(':').unwrap_or((text, ""));
        let kind = match word {
            "disable" => Kind::Disable,
            "click" => Kind::Click(button(rest)?),
            "keys" => Kind::Keys(chord(rest)?),
            "hold" => Kind::Hold(chord(rest)?),
            "toggle" => Kind::Toggle(chord(rest)?),
            "repeat" => {
                let (ms, keys) = rest.split_once(':').ok_or("repeat:milliseconds:keys")?;
                let every_ms = ms.parse().ok().filter(|ms| (20..=10_000).contains(ms));
                Kind::Repeat { every_ms: every_ms.ok_or("repeat every 20 to 10000 ms")?, keys: chord(keys)? }
            }
            "seq" => Kind::Sequence(sequence(rest)?),
            "run" => {
                let (target, args) = rest.split_once('|').unwrap_or((rest, ""));
                if target.trim().is_empty() {
                    return Err("nothing to run".into());
                }
                Kind::Run { target: target.trim().into(), args: args.into() }
            }
            "scroll" => {
                let (horizontal, delta) = match rest {
                    "up" => (false, 120),
                    "down" => (false, -120),
                    "right" => (true, 120),
                    "left" => (true, -120),
                    _ => return Err("scroll:up, down, left or right".into()),
                };
                Kind::Scroll { horizontal, delta }
            }
            "layer" => Kind::Layer(rest.parse().ok().filter(|n| (2..=4).contains(n)).ok_or("layer:2, 3 or 4")?),
            preset => {
                let (_, keys) = PRESETS
                    .iter()
                    .find(|(name, _)| *name == preset && rest.is_empty())
                    .ok_or_else(|| format!("unknown action \"{text}\""))?;
                Kind::Keys(chord(keys)?)
            }
        };
        Ok(Self { text: text.into(), kind })
    }
}

impl TryFrom<String> for Action {
    type Error = String;

    fn try_from(text: String) -> Result<Self, String> {
        text.parse()
    }
}

impl From<Action> for String {
    fn from(action: Action) -> Self {
        action.text
    }
}

impl fmt::Display for Action {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn actions_parse() {
        assert_eq!("keys:ctrl+F5".parse::<Action>().unwrap().kind, Kind::Keys(vec![Key::Vk(0x11), Key::Vk(0x74)]));
        assert_eq!("click:x2".parse::<Action>().unwrap().kind, Kind::Click(Control::X2));
        assert!(
            matches!("seq:+Ctrl c -Ctrl wait:5 -".parse::<Action>().unwrap().kind, Kind::Sequence(s) if s.len() == 5)
        );
        assert_eq!(
            "run:C:\\a b.exe|-x".parse::<Action>().unwrap().kind,
            Kind::Run { target: "C:\\a b.exe".into(), args: "-x".into() }
        );
        for (name, _) in PRESETS {
            assert!(name.parse::<Action>().is_ok(), "{name}");
        }
        for bad in ["", "keys:", "keys:Nope", "click:wheelup", "repeat:1:A", "layer:1", "run: ", "copy:x", "F25"] {
            assert!(bad.parse::<Action>().is_err(), "{bad}");
        }
        assert_eq!(serde_json::to_string(&"copy".parse::<Action>().unwrap()).unwrap(), "\"copy\"");
    }
}
