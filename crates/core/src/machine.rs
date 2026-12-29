//! The mapping state machine. Deterministic: events and time come in, outputs go out.
//! The action is chosen when a button goes down and its release follows that choice.

use std::sync::Arc;

use crate::action::{Action, Control, Key, Kind, Step};
use crate::config::{Entry, Settings, Table};

/// Pointer travel, in pixels, for one wheel notch in move-to-scroll.
const PIXELS_PER_NOTCH: i32 = 40;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Down(Control),
    Up(Control),
    /// A wheel or tilt movement; `delta` is the absolute amount, 120 per notch.
    Wheel(Control, i32),
    Move {
        dx: i32,
        dy: i32,
    },
    Tick,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Out {
    Down(Key),
    Up(Key),
    Wheel { horizontal: bool, delta: i32 },
    Sequence(Vec<Step>),
    Run { target: String, args: String },
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Decision {
    pub swallow: bool,
    pub out: Vec<Out>,
}

#[derive(Debug, Clone)]
enum Latch {
    /// The press went through, so the release does too.
    Pass,
    Swallow,
    Held {
        keys: Vec<Key>,
        since: u64,
    },
    Repeat {
        keys: Vec<Key>,
        every: u64,
        next: u64,
        since: u64,
    },
    Layer(usize),
    /// Tap, hold or chord: not decided yet.
    Pending {
        entry: Arc<Entry>,
        since: u64,
        used: bool,
        holding: Option<Box<Latch>>,
        travel: (i32, i32),
    },
}

#[derive(Debug, Default)]
pub struct Machine {
    latches: [Option<Latch>; 9],
    toggles: Vec<Vec<Key>>,
    held_layers: Vec<usize>,
    hotkey_layer: usize,
    wheel_rest: [i32; 9],
}

fn tap(keys: &[Key], out: &mut Vec<Out>) {
    out.extend(keys.iter().map(|&k| Out::Down(k)));
    out.extend(keys.iter().rev().map(|&k| Out::Up(k)));
}

fn release(latch: &Latch, out: &mut Vec<Out>) {
    match latch {
        Latch::Held { keys, .. } => out.extend(keys.iter().rev().map(|&k| Out::Up(k))),
        Latch::Pending { holding: Some(held), .. } => release(held, out),
        _ => {}
    }
}

impl Machine {
    /// The layer in effect, 0 to 3.
    pub fn layer(&self) -> usize {
        self.held_layers.last().copied().unwrap_or(self.hotkey_layer)
    }

    /// Switches a layer (1 to 3) on, or off if it is on.
    pub fn toggle_layer(&mut self, layer: usize) {
        self.hotkey_layer = if self.hotkey_layer == layer { 0 } else { layer.min(3) };
    }

    /// Whether anything is waiting for time to pass.
    pub fn needs_tick(&self) -> bool {
        self.latches
            .iter()
            .flatten()
            .any(|l| matches!(l, Latch::Held { .. } | Latch::Repeat { .. } | Latch::Pending { .. }))
    }

    fn start(&mut self, action: &Action, now: u64, out: &mut Vec<Out>) -> Latch {
        match &action.kind {
            Kind::Disable => Latch::Swallow,
            Kind::Click(button) => {
                let key = Key::Button(*button);
                out.push(Out::Down(key));
                Latch::Held { keys: vec![key], since: now }
            }
            Kind::Keys(keys) => {
                tap(keys, out);
                Latch::Swallow
            }
            Kind::Hold(keys) => {
                out.extend(keys.iter().map(|&k| Out::Down(k)));
                Latch::Held { keys: keys.clone(), since: now }
            }
            Kind::Toggle(keys) => {
                if let Some(i) = self.toggles.iter().position(|t| t == keys) {
                    self.toggles.remove(i);
                    out.extend(keys.iter().rev().map(|&k| Out::Up(k)));
                } else {
                    out.extend(keys.iter().map(|&k| Out::Down(k)));
                    self.toggles.push(keys.clone());
                }
                Latch::Swallow
            }
            Kind::Repeat { every_ms, keys } => {
                tap(keys, out);
                let every = u64::from(*every_ms);
                Latch::Repeat { keys: keys.clone(), every, next: now + every, since: now }
            }
            Kind::Sequence(steps) => {
                out.push(Out::Sequence(steps.clone()));
                Latch::Swallow
            }
            Kind::Run { target, args } => {
                out.push(Out::Run { target: target.clone(), args: args.clone() });
                Latch::Swallow
            }
            Kind::Scroll { horizontal, delta } => {
                out.push(Out::Wheel { horizontal: *horizontal, delta: *delta });
                Latch::Swallow
            }
            Kind::Layer(n) => {
                self.held_layers.push(n - 1);
                Latch::Layer(n - 1)
            }
        }
    }

    /// Starts an action and ends it at once.
    fn fire(&mut self, action: &Action, now: u64, out: &mut Vec<Out>) {
        match self.start(action, now, out) {
            Latch::Layer(n) => self.drop_layer(n),
            latch => release(&latch, out),
        }
    }

    fn drop_layer(&mut self, layer: usize) {
        if let Some(i) = self.held_layers.iter().rposition(|&l| l == layer) {
            self.held_layers.remove(i);
        }
    }

    fn finish(&mut self, latch: Latch, control: Control, now: u64, settings: &Settings, out: &mut Vec<Out>) -> bool {
        match latch {
            Latch::Pass => return false,
            Latch::Layer(n) => self.drop_layer(n),
            Latch::Pending { holding: Some(held), .. } => {
                self.finish(*held, control, now, settings, out);
            }
            Latch::Pending { entry, since, used: false, holding: None, .. } => {
                let long = now.saturating_sub(since) >= u64::from(settings.tap_hold_ms);
                match (&entry.hold, &entry.tap) {
                    (Some(hold), _) if long => self.fire(hold, now, out),
                    (_, Some(tap)) => self.fire(tap, now, out),
                    _ => tap_self(control, out),
                }
            }
            latch => release(&latch, out),
        }
        true
    }

    /// `table` is `None` when nothing is to be remapped (paused, excluded app, full screen).
    /// Releases of buttons already latched are still followed.
    pub fn step(&mut self, event: Event, table: Option<&Table>, settings: &Settings, now: u64) -> Decision {
        let mut out = Vec::new();
        let layer = self.layer();
        let entry = |c: Control| table.and_then(|t| t.layers[layer][c.index()].as_ref());
        let swallow = match event {
            Event::Down(control) => {
                // The release was lost: end what the earlier press started.
                if let Some(old) = self.latches[control.index()].take() {
                    match old {
                        Latch::Layer(n) => self.drop_layer(n),
                        old => release(&old, &mut out),
                    }
                }
                let latch = if let Some(action) = self.chord(control) {
                    self.fire(&action, now, &mut out);
                    Latch::Swallow
                } else {
                    match entry(control) {
                        Some(e) if e.is_deferred() => {
                            Latch::Pending { entry: e.clone(), since: now, used: false, holding: None, travel: (0, 0) }
                        }
                        Some(e) => match &e.tap {
                            Some(action) => self.start(action, now, &mut out),
                            None => Latch::Pass,
                        },
                        None => Latch::Pass,
                    }
                };
                let swallow = !matches!(latch, Latch::Pass);
                self.latches[control.index()] = Some(latch);
                swallow
            }
            Event::Up(control) => match self.latches[control.index()].take() {
                Some(latch) => self.finish(latch, control, now, settings, &mut out),
                None => false,
            },
            Event::Wheel(control, delta) => {
                if let Some(action) = self.chord(control) {
                    self.notches(control, delta, |m| m.fire(&action, now, &mut out));
                    true
                } else if let Some(action) = entry(control).and_then(|e| e.tap.clone()) {
                    self.notches(control, delta, |m| m.fire(&action, now, &mut out));
                    true
                } else {
                    table.is_some() && scroll(control, delta, settings, &mut out)
                }
            }
            Event::Move { dx, dy } => self.travel(dx, dy, &mut out),
            Event::Tick => {
                self.tick(settings, now, &mut out);
                false
            }
        };
        Decision { swallow, out }
    }

    /// The chord a held button defines for `control`.
    fn chord(&mut self, control: Control) -> Option<Action> {
        for latch in self.latches.iter_mut().flatten() {
            if let Latch::Pending { entry, used, holding: None, .. } = latch
                && let Some((_, action)) = entry.chords.iter().find(|(c, _)| *c == control)
            {
                *used = true;
                return Some(action.clone());
            }
        }
        None
    }

    /// High-resolution wheels send parts of a notch; an action runs once per whole one.
    fn notches(&mut self, control: Control, delta: i32, mut run: impl FnMut(&mut Self)) {
        let rest = &mut self.wheel_rest[control.index()];
        *rest += delta;
        let whole = *rest / 120;
        *rest %= 120;
        for _ in 0..whole.min(10) {
            run(self);
        }
    }

    fn travel(&mut self, dx: i32, dy: i32, out: &mut Vec<Out>) -> bool {
        for latch in self.latches.iter_mut().flatten() {
            if let Latch::Pending { entry, used, travel, .. } = latch
                && entry.move_scroll
            {
                travel.0 += dx;
                travel.1 += dy;
                for (amount, horizontal, sign) in [(&mut travel.0, true, 1), (&mut travel.1, false, -1)] {
                    let notches = *amount / PIXELS_PER_NOTCH;
                    if notches != 0 {
                        *amount %= PIXELS_PER_NOTCH;
                        *used = true;
                        out.push(Out::Wheel { horizontal, delta: sign * notches * 120 });
                    }
                }
                return true;
            }
        }
        false
    }

    fn tick(&mut self, settings: &Settings, now: u64, out: &mut Vec<Out>) {
        let cap = u64::from(settings.hold_cap_ms);
        for control in Control::ALL {
            let Some(mut latch) = self.latches[control.index()].take() else { continue };
            match &mut latch {
                Latch::Held { since, .. } if now.saturating_sub(*since) >= cap => {
                    release(&latch, out);
                    latch = Latch::Swallow;
                }
                Latch::Repeat { keys, every, next, since } => {
                    if now.saturating_sub(*since) >= cap {
                        latch = Latch::Swallow;
                    } else if now >= *next {
                        tap(keys, out);
                        *next = now + *every;
                    }
                }
                Latch::Pending { entry, since, used, holding, .. } => {
                    let waited = now.saturating_sub(*since);
                    if waited >= cap {
                        release(&latch, out);
                        latch = Latch::Swallow;
                    } else if holding.is_none() && !*used && waited >= u64::from(settings.tap_hold_ms) {
                        if let Some(action) = entry.hold.clone() {
                            *holding = Some(Box::new(self.start(&action, now, out)));
                        }
                    } else if let Some(held) = holding
                        && let Latch::Repeat { keys, every, next, .. } = &mut **held
                        && now >= *next
                    {
                        tap(keys, out);
                        *next = now + *every;
                    }
                }
                _ => {}
            }
            self.latches[control.index()] = Some(latch);
        }
    }

    /// Lets go of everything. Buttons whose press we swallowed still have their release swallowed.
    pub fn release_all(&mut self) -> Vec<Out> {
        let mut out = Vec::new();
        for latch in self.latches.iter_mut().flatten() {
            release(latch, &mut out);
            if !matches!(latch, Latch::Pass) {
                *latch = Latch::Swallow;
            }
        }
        for keys in std::mem::take(&mut self.toggles) {
            out.extend(keys.iter().rev().map(|&k| Out::Up(k)));
        }
        self.held_layers.clear();
        self.hotkey_layer = 0;
        self.wheel_rest = [0; 9];
        out
    }
}

/// A button with gestures but no tap action keeps its own click.
fn tap_self(control: Control, out: &mut Vec<Out>) {
    tap(&[Key::Button(control)], out);
}

/// Inversion and speed for a wheel nothing else is bound to.
fn scroll(control: Control, delta: i32, settings: &Settings, out: &mut Vec<Out>) -> bool {
    let (horizontal, sign, invert) = match control {
        Control::WheelUp => (false, 1, settings.invert_vertical),
        Control::WheelDown => (false, -1, settings.invert_vertical),
        Control::TiltRight => (true, 1, settings.invert_horizontal),
        Control::TiltLeft => (true, -1, settings.invert_horizontal),
        _ => return false,
    };
    let speed = if horizontal { 1 } else { settings.scroll_speed.clamp(1, 10) as i32 };
    if !invert && speed == 1 {
        return false;
    }
    let delta = delta * sign * speed * if invert { -1 } else { 1 };
    out.push(Out::Wheel { horizontal, delta });
    true
}

#[cfg(test)]
mod tests;
