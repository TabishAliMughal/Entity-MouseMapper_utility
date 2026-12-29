//! The whole window: profiles on the left; bindings, options or the button test on the right.
//! Edits stay in memory until Save; the engine picks the file up by itself.

use std::path::PathBuf;
use std::time::Duration;

use emm_core::action::{PRESETS, chord};
use emm_core::config::{Config, Device, Entry, LAYERS, Profile};
use emm_core::{Action, Control};
use emm_engine::devices::{self, Mouse};
use emm_engine::win::{buttons_swapped, elevated_by_uac};
use emm_engine::{config_path, installed, portable};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Selectable as _, Sizable as _, TitleBar, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use crate::system::{System, set_dark_frame};
use crate::{shell, theme};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Bindings,
    Options,
    Test,
}

/// The text fields. Each writes into the configuration as it is typed in.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Field {
    Name,
    Process,
    Class,
    Title,
    Tap,
    Hold,
    Chord,
    Panic,
    Layer2,
    Layer3,
    Layer4,
    TapMs,
    HoldSeconds,
    Speed,
}

const FIELDS: [(Field, &str); 14] = [
    (Field::Name, "Profile name"),
    (Field::Process, "Program, such as chrome.exe"),
    (Field::Class, "Window class (optional)"),
    (Field::Title, "Window title, * matches anything (optional)"),
    (Field::Tap, "No change"),
    (Field::Hold, "Nothing"),
    (Field::Chord, "Action for this chord"),
    (Field::Panic, "Ctrl+Alt+Shift+Pause"),
    (Field::Layer2, "None"),
    (Field::Layer3, "None"),
    (Field::Layer4, "None"),
    (Field::TapMs, "300"),
    (Field::HoldSeconds, "60"),
    (Field::Speed, "1"),
];

/// Choices offered beside an action field; all of them can be edited afterwards.
const CHOICES: &[&str] = &[
    "disable",
    "click:left",
    "click:right",
    "click:middle",
    "click:x1",
    "click:x2",
    "keys:Ctrl+C",
    "hold:Ctrl",
    "toggle:Shift",
    "repeat:100:Space",
    "seq:+Ctrl C -Ctrl wait:100 Enter",
    "run:notepad.exe",
    "scroll:up",
    "scroll:down",
    "scroll:left",
    "scroll:right",
    "layer:2",
    "layer:3",
    "layer:4",
];

pub struct View {
    config: Config,
    saved: Config,
    path: PathBuf,
    message: String,
    error: bool,
    /// An import waiting for the user to accept the programs it can start.
    pending: Option<Config>,
    mice: Vec<Mouse>,
    system: System,
    page: Page,
    /// `None` is Default.
    profile: Option<usize>,
    /// Empty is all mice.
    device: String,
    layer: usize,
    control: Control,
    chord_control: Control,
    inputs: Vec<Entity<InputState>>,
    recording: Option<Field>,
    pressed: Vec<String>,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl View {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let system = System::read();
        let path = config_path();
        let (config, message, error) = match Config::load(&path, buttons_swapped()) {
            Ok(config) => (config, String::new(), false),
            Err(e) => {
                (Config::default(), format!("The settings file could not be read and is left as it is: {e}"), true)
            }
        };
        let inputs: Vec<_> =
            FIELDS.iter().map(|&(_, hint)| cx.new(|cx| InputState::new(window, cx).placeholder(hint))).collect();
        let mut subscriptions: Vec<_> = inputs
            .iter()
            .zip(FIELDS)
            .map(|(input, (field, _))| {
                cx.subscribe_in(input, window, move |this, input, event: &InputEvent, _, cx| {
                    if matches!(event, InputEvent::Change) {
                        let text = input.read(cx).value().to_string();
                        this.typed(field, &text);
                        cx.notify();
                    }
                })
            })
            .collect();
        subscriptions.push(cx.observe_window_activation(window, |this, window, cx| {
            this.mice = devices::list();
            let system = System::read();
            if system != this.system {
                this.system = system;
                this.paint(window, cx);
            }
            cx.notify();
        }));
        // Keep the engine hands-off while the button test is showing.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(2)).await;
                let alive = this.update(cx, |this, cx| {
                    this.mice = devices::list();
                    if this.page == Page::Test {
                        shell::test_mode(5);
                    }
                    cx.notify();
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
        let mut view = Self {
            saved: config.clone(),
            config,
            path,
            message,
            error,
            pending: None,
            mice: devices::list(),
            system,
            page: Page::Bindings,
            profile: None,
            device: String::new(),
            layer: 0,
            control: Control::X1,
            chord_control: Control::WheelUp,
            inputs,
            recording: None,
            pressed: Vec::new(),
            focus: cx.focus_handle(),
            _subscriptions: subscriptions,
        };
        view.paint(window, cx);
        view.fill(window, cx);
        view
    }

    fn paint(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        theme::apply(&self.system, cx);
        let glass = self.system.glass();
        window.set_background_appearance(if glass {
            WindowBackgroundAppearance::MicaBackdrop
        } else {
            WindowBackgroundAppearance::Opaque
        });
        if let Ok(handle) = HasWindowHandle::window_handle(window)
            && let RawWindowHandle::Win32(handle) = handle.as_raw()
        {
            set_dark_frame(handle.hwnd.get() as _, self.system.dark);
        }
    }

    fn profile(&self) -> &Profile {
        self.config.profile(self.profile)
    }

    fn profile_mut(&mut self) -> &mut Profile {
        match self.profile {
            Some(i) if i < self.config.profiles.len() => &mut self.config.profiles[i],
            _ => &mut self.config.default,
        }
    }

    fn entry(&self) -> Option<&Entry> {
        self.profile().layers[self.layer].iter().find(|e| e.control == self.control && e.device == self.device)
    }

    /// Changes the selected binding, dropping it when nothing is left of it.
    fn edit(&mut self, change: impl FnOnce(&mut Entry)) {
        let (device, control, layer) = (self.device.clone(), self.control, self.layer);
        let entries = &mut self.profile_mut().layers[layer];
        let index = entries.iter().position(|e| e.control == control && e.device == device).unwrap_or_else(|| {
            entries.push(Entry::new(&device, control));
            entries.len() - 1
        });
        change(&mut entries[index]);
        if entries[index].is_empty() {
            entries.remove(index);
        }
        // Remember the device, so its page stays while it is unplugged.
        if !device.is_empty() && !self.config.devices.iter().any(|d| d.id == device) {
            let name = self.mice.iter().find(|m| m.id == device).map_or_else(String::new, |m| m.name.clone());
            self.config.devices.push(Device { id: device, name, learned: Vec::new() });
        }
    }

    fn value(&self, field: Field) -> String {
        let (p, s, e) = (self.profile(), &self.config.settings, self.entry());
        let action = |a: Option<&Action>| a.map(Action::to_string).unwrap_or_default();
        match field {
            Field::Name => p.name.clone(),
            Field::Process => p.process.clone(),
            Field::Class => p.class.clone(),
            Field::Title => p.title.clone(),
            Field::Tap => action(e.and_then(|e| e.tap.as_ref())),
            Field::Hold => action(e.and_then(|e| e.hold.as_ref())),
            Field::Chord => action(e.and_then(|e| e.chords.iter().find(|c| c.0 == self.chord_control).map(|c| &c.1))),
            Field::Panic => s.panic_hotkey.clone(),
            Field::Layer2 => s.layer_hotkeys[0].clone(),
            Field::Layer3 => s.layer_hotkeys[1].clone(),
            Field::Layer4 => s.layer_hotkeys[2].clone(),
            Field::TapMs => s.tap_hold_ms.to_string(),
            Field::HoldSeconds => (s.hold_cap_ms / 1000).to_string(),
            Field::Speed => s.scroll_speed.to_string(),
        }
    }

    /// Puts the current values into the fields.
    fn fill(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for (input, (field, _)) in self.inputs.iter().zip(FIELDS) {
            let value = self.value(field);
            input.update(cx, |input, cx| input.set_value(value, window, cx));
        }
    }

    fn typed(&mut self, field: Field, text: &str) {
        let action = match field {
            Field::Tap | Field::Hold | Field::Chord if !text.is_empty() => match text.parse::<Action>() {
                Ok(action) => Some(action),
                Err(e) => return self.say(e, true),
            },
            _ => None,
        };
        let number = text.parse::<u32>().ok();
        match field {
            Field::Name => self.profile_mut().name = text.into(),
            Field::Process => self.profile_mut().process = text.into(),
            Field::Class => self.profile_mut().class = text.into(),
            Field::Title => self.profile_mut().title = text.into(),
            Field::Tap => self.edit(|e| e.tap = action),
            Field::Hold => self.edit(|e| e.hold = action),
            Field::Chord => {
                let other = self.chord_control;
                self.edit(|e| {
                    e.chords.retain(|c| c.0 != other);
                    e.chords.extend(action.map(|a| (other, a)));
                });
            }
            Field::Panic => self.config.settings.panic_hotkey = text.into(),
            Field::Layer2 => self.config.settings.layer_hotkeys[0] = text.into(),
            Field::Layer3 => self.config.settings.layer_hotkeys[1] = text.into(),
            Field::Layer4 => self.config.settings.layer_hotkeys[2] = text.into(),
            Field::TapMs => self.config.settings.tap_hold_ms = number.unwrap_or(0),
            Field::HoldSeconds => self.config.settings.hold_cap_ms = number.unwrap_or(0).saturating_mul(1000),
            Field::Speed => self.config.settings.scroll_speed = number.unwrap_or(0),
        }
        self.say(self.config.validate(buttons_swapped()).err().unwrap_or_default(), true);
    }

    fn say(&mut self, message: impl Into<String>, error: bool) {
        self.message = message.into();
        self.error = error;
    }

    fn save(&mut self) {
        match self.config.save(&self.path, buttons_swapped()) {
            Ok(()) => {
                self.saved = self.config.clone();
                self.apply();
            }
            Err(e) => self.say(e, true),
        }
    }

    /// Says whether what was just saved is really in use.
    fn apply(&mut self) {
        if !shell::engine_running() {
            self.say("Saved. Starting the engine.", false);
            self.start_engine();
        } else if shell::foreign_engine().is_some() {
            self.say("Saved, but not applied. Press \"Use this copy\".", true);
        } else {
            match shell::reload() {
                emm_engine::RELOADED => self.say("Saved and applied", false),
                emm_engine::UNREADABLE => self.say("Saved, but the engine could not read it", true),
                _ => self
                    .say("Saved. The engine did not confirm: choose Exit on its tray icon and start it again.", true),
            }
        }
    }

    fn start_engine(&mut self) {
        if !shell::start_engine() {
            self.say("emm-engine.exe could not be started. Extract the whole zip to one folder.", true);
        }
    }

    /// Swaps a running engine from another folder for the one beside this window.
    fn replace_engine(&mut self, cx: &mut Context<Self>) {
        shell::close_engine();
        cx.spawn(async move |this, cx| {
            for _ in 0..30 {
                cx.background_executor().timer(Duration::from_millis(100)).await;
                if !shell::engine_running() {
                    break;
                }
            }
            let _ = this.update(cx, |this, cx| {
                if shell::engine_running() {
                    this.say("The other engine did not close. Choose Exit on its tray icon.", true);
                } else {
                    this.start_engine();
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn import(&mut self, cx: &mut Context<Self>) {
        let paths =
            cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: None });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else { return };
            let Some(path) = paths.first() else { return };
            let loaded = Config::load(path, buttons_swapped());
            let _ = this.update(cx, |this, cx| {
                match loaded {
                    Ok(config) => {
                        let runs = config.runs();
                        if runs.is_empty() {
                            this.config = config;
                            this.profile = None;
                            this.say("Imported. Save to apply it.", false);
                        } else {
                            this.say(format!("This file can start: {}", runs.join(", ")), true);
                            this.pending = Some(config);
                        }
                    }
                    Err(e) => this.say(e, true),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn export(&mut self, cx: &mut Context<Self>) {
        let directory = std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_default();
        let chosen = cx.prompt_for_new_path(&directory, Some("mouse-mapper.json"));
        let config = self.config.clone();
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(path))) = chosen.await else { return };
            let result = config.save(&path, buttons_swapped());
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(()) => this.say("Exported", false),
                    Err(e) => this.say(e, true),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(field) = self.recording else { return };
        cx.stop_propagation();
        let k = &event.keystroke;
        if matches!(k.key.as_str(), "control" | "shift" | "alt" | "platform") {
            return;
        }
        let key = if k.key == "escape" { "Esc" } else { k.key.as_str() };
        let mut text = String::new();
        for (on, name) in [
            (k.modifiers.control, "Ctrl+"),
            (k.modifiers.alt, "Alt+"),
            (k.modifiers.shift, "Shift+"),
            (k.modifiers.platform, "Win+"),
        ] {
            if on {
                text.push_str(name);
            }
        }
        text.push_str(&if key.len() == 1 { key.to_uppercase() } else { key.to_owned() });
        self.recording = None;
        if chord(&text).is_err() {
            self.say(format!("\"{key}\" cannot be recorded; type the name instead"), true);
        } else {
            let text = if matches!(field, Field::Tap | Field::Hold | Field::Chord) {
                format!("{}:{text}", if field == Field::Hold { "hold" } else { "keys" })
            } else {
                text
            };
            self.set_field(field, text, window, cx);
        }
        cx.notify();
    }

    fn set_field(&mut self, field: Field, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.typed(field, &text);
        let input = &self.inputs[field as usize];
        input.update(cx, |input, cx| input.set_value(text, window, cx));
    }

    fn observed(&mut self, control: Control) {
        if self.page != Page::Test {
            return;
        }
        self.pressed.insert(0, control.label().into());
        self.pressed.truncate(12);
        // A press proves a control the driver did not report.
        if let Some(mouse) = self.mice.iter().find(|m| m.id == self.device)
            && !mouse.controls(&[]).contains(&control)
        {
            let name = mouse.name.clone();
            let id = mouse.id.clone();
            let index = self.config.devices.iter().position(|d| d.id == id).unwrap_or_else(|| {
                self.config.devices.push(Device { id, name, learned: Vec::new() });
                self.config.devices.len() - 1
            });
            let learned = &mut self.config.devices[index].learned;
            if !learned.contains(&control) {
                learned.push(control);
            }
        }
    }

    fn controls(&self) -> Vec<Control> {
        let learned = self.config.devices.iter().find(|d| d.id == self.device).map_or(&[][..], |d| &d.learned);
        match self.mice.iter().find(|m| m.id == self.device) {
            Some(mouse) => mouse.controls(learned),
            None => Control::ALL.to_vec(),
        }
    }

    // Building blocks.

    fn button(
        &self,
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        cx: &mut Context<Self>,
        click: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Button {
        let id: SharedString = id.into();
        Button::new(id).label(label).small().on_click(cx.listener(move |this, _, window, cx| {
            click(this, window, cx);
            cx.notify();
        }))
    }

    /// A button that shows a selection and refills the fields.
    fn tab(
        &self,
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        selected: bool,
        cx: &mut Context<Self>,
        select: impl Fn(&mut Self) + 'static,
    ) -> Button {
        self.button(id, label, cx, move |this, window, cx| {
            select(this);
            this.recording = None;
            this.say("", false);
            this.fill(window, cx);
        })
        .selected(selected)
        .when(selected, |b| b.primary())
    }

    fn check(
        &self,
        id: &'static str,
        label: &'static str,
        on: bool,
        cx: &mut Context<Self>,
        set: impl Fn(&mut Self, bool) + 'static,
    ) -> Checkbox {
        Checkbox::new(id).label(label).checked(on).on_click(cx.listener(move |this, on: &bool, _, cx| {
            set(this, *on);
            cx.notify();
        }))
    }

    fn field(&self, label: &'static str, field: Field) -> Div {
        h_flex()
            .gap_2()
            .child(div().w(px(130.)).text_sm().child(label))
            .child(div().w(px(300.)).child(Input::new(&self.inputs[field as usize]).small()))
    }

    fn action_field(&self, label: &'static str, field: Field, cx: &mut Context<Self>) -> Div {
        let view = cx.entity().downgrade();
        let menu = move |mut menu: PopupMenu, _: &mut Window, _: &mut gpui_kit::Context<PopupMenu>| {
            for choice in CHOICES.iter().copied().chain(PRESETS.iter().map(|p| p.0)).chain([""]) {
                let view = view.clone();
                let label = if choice.is_empty() { "No change" } else { choice };
                menu = menu.item(PopupMenuItem::new(label).on_click(move |_, window, cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.set_field(field, choice.into(), window, cx);
                        cx.notify();
                    });
                }));
            }
            menu.max_h(px(420.)).scrollable(true)
        };
        let recording = self.recording == Some(field);
        self.field(label, field)
            .child(
                Button::new(SharedString::from(format!("choose-{label}"))).label("Choose").small().dropdown_menu(menu),
            )
            .child(self.button(
                format!("record-{label}"),
                if recording { "Press keys…" } else { "Record" },
                cx,
                move |this, window, cx| {
                    this.recording = Some(field);
                    window.focus(&this.focus, cx);
                },
            ))
    }

    fn sidebar(&self, cx: &mut Context<Self>) -> Div {
        let bindings = self.page == Page::Bindings;
        let names: Vec<(Option<usize>, String)> = std::iter::once((None, "Default".to_owned()))
            .chain(self.config.profiles.iter().enumerate().map(|(i, p)| (Some(i), p.name.clone())))
            .collect();
        let mut list =
            v_flex().gap_1().child(div().text_sm().text_color(cx.theme().muted_foreground).child("Profiles"));
        for (index, name) in names {
            let selected = bindings && self.profile == index;
            list = list.child(self.tab(format!("profile-{index:?}"), name, selected, cx, move |this| {
                this.profile = index;
                this.page = Page::Bindings;
            }));
        }
        list = list.child(self.button("add-profile", "Add program…", cx, |this, window, cx| {
            let number = this.config.profiles.len() + 1;
            this.config.profiles.push(Profile {
                name: format!("Program {number}"),
                process: "program.exe".into(),
                ..Profile::default()
            });
            this.profile = Some(number - 1);
            this.page = Page::Bindings;
            this.fill(window, cx);
        }));
        v_flex().w(px(200.)).h_full().p_3().gap_3().justify_between().bg(cx.theme().sidebar).child(list).child(
            v_flex()
                .gap_1()
                .child(self.tab("options", "Options", self.page == Page::Options, cx, |this| this.page = Page::Options))
                .child(self.tab("test", "Button test", self.page == Page::Test, cx, |this| {
                    this.page = Page::Test;
                    shell::test_mode(5);
                })),
        )
    }

    fn devices_row(&self, cx: &mut Context<Self>) -> Div {
        let mut known: Vec<(String, String)> = vec![(String::new(), "All mice".into())];
        for mouse in &self.mice {
            if !known.iter().any(|k| k.0 == mouse.id) {
                known.push((mouse.id.clone(), mouse.name.clone()));
            }
        }
        for device in &self.config.devices {
            if !known.iter().any(|k| k.0 == device.id) {
                known.push((device.id.clone(), format!("{} (not connected)", device.name)));
            }
        }
        let mut row = h_flex().gap_1().flex_wrap();
        for (id, name) in known {
            let selected = self.device == id;
            row = row.child(self.tab(format!("device-{id}"), name, selected, cx, move |this| this.device = id.clone()));
        }
        row
    }

    fn bindings(&self, cx: &mut Context<Self>) -> Div {
        let profile = self.profile();
        let mut page = v_flex().gap_3();
        if let Some(index) = self.profile {
            page = page
                .child(self.field("Name", Field::Name))
                .child(self.field("Program", Field::Process))
                .child(self.field("Window class", Field::Class))
                .child(self.field("Window title", Field::Title))
                .child(
                    h_flex()
                        .gap_3()
                        .flex_wrap()
                        .child(
                            self.check("enabled", "Enabled", profile.enabled, cx, |t, on| t.profile_mut().enabled = on),
                        )
                        .child(self.check("focus", "Follow the focused window", profile.follow_focus, cx, |t, on| {
                            t.profile_mut().follow_focus = on;
                        }))
                        .child(self.check("nothing", "Do nothing in this app", profile.do_nothing, cx, |t, on| {
                            t.profile_mut().do_nothing = on;
                        }))
                        .child(self.check("full", "Keep mapping in full screen", profile.full_screen, cx, |t, on| {
                            t.profile_mut().full_screen = on;
                        })),
                )
                .child(
                    h_flex()
                        .gap_1()
                        .child(self.button("up", "Higher priority", cx, move |this, _, _| {
                            if index > 0 && index < this.config.profiles.len() {
                                this.config.profiles.swap(index, index - 1);
                                this.profile = Some(index - 1);
                            }
                        }))
                        .child(self.button("remove", "Remove profile", cx, move |this, window, cx| {
                            if index < this.config.profiles.len() {
                                this.config.profiles.remove(index);
                                this.profile = None;
                                this.fill(window, cx);
                            }
                        })),
                );
        }
        let mut layers = h_flex().gap_1();
        for layer in 0..LAYERS {
            layers = layers.child(self.tab(
                format!("layer-{layer}"),
                format!("Layer {}", layer + 1),
                self.layer == layer,
                cx,
                move |this| this.layer = layer,
            ));
        }
        let mut list = v_flex().gap_1().w(px(230.)).flex_none();
        for control in self.controls() {
            let set = profile.layers[self.layer].iter().any(|e| e.control == control && e.device == self.device);
            let label = format!("{}{}", control.label(), if set { "  •" } else { "" });
            list = list.child(
                self.tab(format!("control-{control:?}"), label, self.control == control, cx, move |this| {
                    this.control = control;
                })
                .justify_start(),
            );
        }
        let wheel = self.control.is_wheel();
        let entry = self.entry();
        let mut editor = v_flex()
            .gap_2()
            .p_3()
            .rounded(px(16.))
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().secondary.opacity(0.6))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(self.control.label()))
            .child(self.action_field(if wheel { "Each notch" } else { "Press" }, Field::Tap, cx));
        if !wheel {
            let move_scroll = entry.is_some_and(|e| e.move_scroll);
            let mut others = h_flex().gap_1().flex_wrap();
            for other in Control::ALL.into_iter().filter(|&c| c != self.control) {
                let set = entry.is_some_and(|e| e.chords.iter().any(|c| c.0 == other));
                let label = format!("{}{}", other.label(), if set { "  •" } else { "" });
                let selected = self.chord_control == other;
                others = others.child(
                    self.tab(format!("chord-{other:?}"), label, selected, cx, move |t| t.chord_control = other)
                        .xsmall(),
                );
            }
            editor = editor
                .child(self.action_field("Press and hold", Field::Hold, cx))
                .child(self.check("move-scroll", "Moving the mouse while held scrolls", move_scroll, cx, |t, on| {
                    t.edit(|e| e.move_scroll = on);
                }))
                .child(div().text_sm().child("Chord: while this is held, press"))
                .child(others)
                .child(self.action_field("Then do", Field::Chord, cx));
        }
        if self.config.is_unmapped() {
            page = page.child(div().font_weight(FontWeight::SEMIBOLD).child(
                "Nothing is remapped yet. Pick a button below, choose what it does under \"Press\", then Save.",
            ));
        }
        if matches!(self.control, Control::Left | Control::Right | Control::Middle)
            && entry.is_some_and(Entry::is_deferred)
        {
            editor = editor.child(
                div()
                    .text_sm()
                    .text_color(cx.theme().danger)
                    .child("With a hold or chord, this button clicks only when released, so you cannot drag with it."),
            );
        }
        let (layer, control) = (self.layer, self.control);
        if self.device.is_empty() && self.profile().has_own(layer, control) {
            editor = editor
                .child(div().text_sm().text_color(cx.theme().danger).child(
                    "A mouse has its own setting for this button, so what you choose under All mice does not reach it.",
                ))
                .child(self.button(
                    "drop-own",
                    "Use the All mice setting for every mouse",
                    cx,
                    move |this, window, cx| {
                        this.profile_mut().drop_own(layer, control);
                        this.fill(window, cx);
                    },
                ));
        }
        page.child(self.devices_row(cx)).child(layers).child(h_flex().gap_3().items_start().child(list).child(editor))
    }

    fn options(&self, cx: &mut Context<Self>) -> Div {
        let s = &self.config.settings;
        let logon = shell::starts_at_logon();
        let admin = self.path.starts_with(emm_engine::admin_dir());
        let admin_row = if portable() || !installed() {
            div().text_sm().child("Working in administrator windows needs the installed version.")
        } else {
            div().child(self.button(
                "admin",
                if admin { "Stop working in administrator windows" } else { "Also work in administrator windows…" },
                cx,
                move |this, _, _| {
                    let argument = if admin { "--elevate-remove" } else { "--elevate-install" };
                    if shell::elevate_engine(argument) {
                        this.say("Reopen this window once Windows has finished.", false);
                    } else {
                        this.say("Cancelled", true);
                    }
                },
            ))
        };
        v_flex()
            .gap_3()
            .child(self.field("Panic hotkey", Field::Panic))
            .child(self.field("Layer 2 hotkey", Field::Layer2))
            .child(self.field("Layer 3 hotkey", Field::Layer3))
            .child(self.field("Layer 4 hotkey", Field::Layer4))
            .child(self.field("Hold after (ms)", Field::TapMs))
            .child(self.field("Longest hold (s)", Field::HoldSeconds))
            .child(self.field("Scroll speed", Field::Speed))
            .child(self.check("invert-v", "Invert vertical scrolling", s.invert_vertical, cx, |t, on| {
                t.config.settings.invert_vertical = on;
            }))
            .child(self.check("invert-h", "Invert horizontal scrolling", s.invert_horizontal, cx, |t, on| {
                t.config.settings.invert_horizontal = on;
            }))
            .child(self.check("full-pass", "Pause in full-screen apps", s.full_screen_pass, cx, |t, on| {
                t.config.settings.full_screen_pass = on;
            }))
            .child(self.check("injected", "Also remap input made by other software", s.remap_injected, cx, |t, on| {
                t.config.settings.remap_injected = on;
            }))
            .child(self.check("logon", "Start at sign-in", logon, cx, |t, on| {
                if !shell::set_start_at_logon(on) {
                    t.say("Windows did not accept the change", true);
                }
            }))
            .child(admin_row)
            .child(
                h_flex()
                    .gap_2()
                    .child(self.button("import", "Import…", cx, |this, _, cx| this.import(cx)))
                    .child(self.button("export", "Export…", cx, |this, _, cx| this.export(cx))),
            )
    }

    fn test(&self, cx: &mut Context<Self>) -> Div {
        let pad = div()
            .id("test-pad")
            .w_full()
            .h(px(220.))
            .rounded(px(16.))
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().secondary.opacity(0.6))
            .flex()
            .items_center()
            .justify_center()
            .child("Press buttons and turn the wheel here")
            .on_any_mouse_down(cx.listener(|this, event: &MouseDownEvent, _, cx| {
                this.observed(match event.button {
                    MouseButton::Left => Control::Left,
                    MouseButton::Right => Control::Right,
                    MouseButton::Middle => Control::Middle,
                    MouseButton::Navigate(NavigationDirection::Back) => Control::X1,
                    MouseButton::Navigate(NavigationDirection::Forward) => Control::X2,
                });
                cx.notify();
            }))
            .on_scroll(cx.listener(|this, event: &ScrollEvent, window, cx| {
                let delta = event.delta.pixel_delta(window.line_height());
                if delta.y != px(0.) {
                    this.observed(if delta.y > px(0.) { Control::WheelUp } else { Control::WheelDown });
                } else if delta.x != px(0.) {
                    this.observed(if delta.x > px(0.) { Control::TiltLeft } else { Control::TiltRight });
                }
                cx.notify();
            }));
        let mut page = v_flex()
            .gap_3()
            .child(div().text_sm().child(
                "Mappings are paused while this page is open. Choose your mouse to add controls it did not report.",
            ))
            .child(self.devices_row(cx))
            .child(pad);
        for (i, line) in self.pressed.iter().enumerate() {
            page = page
                .child(div().text_sm().when(i > 0, |d| d.text_color(cx.theme().muted_foreground)).child(line.clone()));
        }
        for mouse in &self.mice {
            page = page.child(div().text_xs().text_color(cx.theme().muted_foreground).child(format!(
                "{} ({}): reports {} buttons{}",
                mouse.name,
                mouse.id,
                mouse.buttons,
                if mouse.tilt { " and a tilt wheel" } else { "" }
            )));
        }
        page
    }
}

impl Render for View {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.page != Page::Test {
            // Leaving the test page ends the pause at once.
            self.pressed.clear();
        }
        let content = match self.page {
            Page::Bindings => self.bindings(cx),
            Page::Options => self.options(cx),
            Page::Test => self.test(cx),
        };
        let changed = self.config != self.saved;
        let running = shell::engine_running();
        let foreign = shell::foreign_engine();
        let needs_admin = self.path.starts_with(emm_engine::admin_dir()) && !elevated_by_uac();
        let footer = h_flex()
            .p_3()
            .gap_2()
            .border_t_1()
            .border_color(cx.theme().border)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_sm()
                    .when(self.error, |d| d.text_color(cx.theme().danger))
                    .child(self.message.clone()),
            )
            .when(self.pending.is_some(), |row| {
                row.child(self.button("accept", "Import anyway", cx, |this, window, cx| {
                    if let Some(config) = this.pending.take() {
                        this.config = config;
                        this.profile = None;
                        this.say("Imported. Save to apply it.", false);
                        this.fill(window, cx);
                    }
                }))
            })
            .when(!running, |row| {
                row.child(div().text_sm().child("Not remapping: the engine is not running")).child(self.button(
                    "start",
                    "Start",
                    cx,
                    |this, _, _| this.start_engine(),
                ))
            })
            .when_some(foreign, |row, folder| {
                row.child(div().text_sm().text_color(cx.theme().danger).child(format!(
                    "These settings are not in use: the engine running now is another copy, in {}",
                    folder.display()
                )))
                .child(self.button("replace", "Use this copy", cx, |this, _, cx| this.replace_engine(cx)))
            })
            .when(needs_admin, |row| {
                row.child(self.button("elevate", "Edit as administrator", cx, |_, _, cx| {
                    if shell::restart_elevated() {
                        cx.quit();
                    }
                }))
            })
            .child(
                self.button("revert", "Discard changes", cx, |this, window, cx| {
                    this.config = this.saved.clone();
                    this.profile = None;
                    this.pending = None;
                    this.say("", false);
                    this.fill(window, cx);
                })
                .disabled(!changed),
            )
            .child(
                self.button("save", "Save", cx, |this, _, _| this.save()).primary().disabled(!changed || needs_admin),
            );
        v_flex()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .track_focus(&self.focus)
            .capture_key_down(cx.listener(Self::key))
            .child(TitleBar::new().child("Entity Mouse Mapper"))
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .items_start()
                    .child(self.sidebar(cx))
                    .child(div().id("content").flex_1().h_full().p_4().overflow_y_scroll().child(content)),
            )
            .child(footer)
    }
}
