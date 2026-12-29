use super::*;
use crate::config::{Config, Entry};
use crate::ledger::Ledger;

use Control::{Middle, TiltRight, WheelDown, WheelUp, X1, X2};

fn act(text: &str) -> Option<Action> {
    Some(text.parse().unwrap())
}

fn table(entries: Vec<Entry>) -> Table {
    let mut c = Config::default();
    c.default.layers[0] = entries;
    c.table(None, "")
}

fn bind(control: Control, tap: &str) -> Entry {
    Entry { tap: act(tap), ..Entry::new("", control) }
}

fn down(k: u16) -> Out {
    Out::Down(Key::Vk(k))
}

fn up(k: u16) -> Out {
    Out::Up(Key::Vk(k))
}

struct Rig {
    m: Machine,
    t: Table,
    s: Settings,
}

impl Rig {
    fn new(entries: Vec<Entry>) -> Self {
        Self { m: Machine::default(), t: table(entries), s: Settings::default() }
    }

    fn at(&mut self, now: u64, e: Event) -> Decision {
        self.m.step(e, Some(&self.t), &self.s, now)
    }
}

#[test]
fn unbound_controls_pass() {
    let mut r = Rig::new(vec![]);
    for e in [Event::Down(X1), Event::Up(X1), Event::Wheel(WheelUp, 120), Event::Move { dx: 1, dy: 1 }] {
        assert_eq!(r.at(0, e), Decision::default());
    }
}

#[test]
fn shortcuts_tap_and_clicks_follow_the_button() {
    let mut r = Rig::new(vec![bind(X1, "keys:Ctrl+C"), bind(X2, "click:middle")]);
    assert_eq!(r.at(0, Event::Down(X1)).out, [down(17), down(67), up(67), up(17)]);
    assert_eq!(r.at(1, Event::Up(X1)), Decision { swallow: true, out: vec![] });
    assert_eq!(r.at(2, Event::Down(X2)).out, [Out::Down(Key::Button(Middle))]);
    assert_eq!(r.at(3, Event::Up(X2)).out, [Out::Up(Key::Button(Middle))]);
}

#[test]
fn release_follows_the_press_after_the_profile_changes() {
    let mut r = Rig::new(vec![bind(X1, "hold:Ctrl")]);
    r.at(0, Event::Down(X1));
    let d = r.m.step(Event::Up(X1), None, &r.s, 5);
    assert_eq!(d, Decision { swallow: true, out: vec![up(17)] });
    assert_eq!(r.m.step(Event::Down(X1), None, &r.s, 6), Decision::default());
    assert_eq!(r.at(7, Event::Up(X1)), Decision::default());
}

#[test]
fn a_lost_release_is_made_good_at_the_next_press() {
    let mut r = Rig::new(vec![bind(X1, "hold:Ctrl")]);
    r.at(0, Event::Down(X1));
    assert_eq!(r.at(9, Event::Down(X1)).out, [up(17), down(17)]);
}

#[test]
fn tap_or_hold() {
    let entry = Entry { tap: act("keys:A"), hold: act("hold:Shift"), ..Entry::new("", X1) };
    let mut r = Rig::new(vec![entry]);
    assert!(r.at(0, Event::Down(X1)).swallow);
    assert_eq!(r.at(100, Event::Up(X1)).out, [down(65), up(65)]);
    r.at(1000, Event::Down(X1));
    assert_eq!(r.at(1200, Event::Tick).out, []);
    assert_eq!(r.at(1300, Event::Tick).out, [down(16)]);
    assert_eq!(r.at(1400, Event::Up(X1)).out, [up(16)]);
}

#[test]
fn chords_and_the_plain_click_of_a_chord_button() {
    let entry = Entry { chords: vec![(WheelUp, "volume-up".parse().unwrap())], ..Entry::new("", Middle) };
    let mut r = Rig::new(vec![entry]);
    r.at(0, Event::Down(Middle));
    assert_eq!(r.at(1, Event::Wheel(WheelUp, 120)).out, [down(0xAF), up(0xAF)]);
    assert_eq!(r.at(2, Event::Up(Middle)).out, []);
    r.at(3, Event::Down(Middle));
    assert_eq!(r.at(4, Event::Up(Middle)).out, [Out::Down(Key::Button(Middle)), Out::Up(Key::Button(Middle))]);
}

#[test]
fn move_to_scroll() {
    let mut r = Rig::new(vec![Entry { move_scroll: true, ..Entry::new("", Middle) }]);
    r.at(0, Event::Down(Middle));
    assert_eq!(r.at(1, Event::Move { dx: 0, dy: 30 }), Decision { swallow: true, out: vec![] });
    assert_eq!(r.at(2, Event::Move { dx: 0, dy: 60 }).out, [Out::Wheel { horizontal: false, delta: -240 }]);
    assert_eq!(r.at(3, Event::Up(Middle)).out, []);
}

#[test]
fn held_and_hotkey_layers() {
    let mut c = Config::default();
    c.default.layers[0] = vec![bind(X1, "layer:2"), bind(X2, "keys:A")];
    c.default.layers[1] = vec![bind(X2, "keys:B")];
    let mut r = Rig { m: Machine::default(), t: c.table(None, ""), s: Settings::default() };
    r.at(0, Event::Down(X1));
    assert_eq!(r.at(1, Event::Down(X2)).out, [down(66), up(66)]);
    r.at(2, Event::Up(X2));
    r.at(3, Event::Up(X1));
    assert_eq!(r.at(4, Event::Down(X2)).out, [down(65), up(65)]);
    r.at(5, Event::Up(X2));
    r.m.toggle_layer(1);
    assert_eq!(r.at(6, Event::Down(X2)).out, [down(66), up(66)]);
}

#[test]
fn toggles_repeats_and_the_hold_limit() {
    let mut r = Rig::new(vec![bind(X1, "toggle:Shift"), bind(X2, "repeat:100:A"), bind(Middle, "hold:Ctrl")]);
    assert_eq!(r.at(0, Event::Down(X1)).out, [down(16)]);
    r.at(1, Event::Up(X1));
    assert_eq!(r.at(2, Event::Down(X1)).out, [up(16)]);
    r.at(3, Event::Up(X1));
    r.at(10, Event::Down(X2));
    assert_eq!(r.at(50, Event::Tick).out, []);
    assert_eq!(r.at(120, Event::Tick).out, [down(65), up(65)]);
    r.at(130, Event::Up(X2));
    assert_eq!(r.at(900, Event::Tick).out, []);
    r.at(1000, Event::Down(Middle));
    assert_eq!(r.at(61_000, Event::Tick).out, [up(17)]);
    assert_eq!(r.at(62_000, Event::Up(Middle)), Decision { swallow: true, out: vec![] });
}

#[test]
fn wheel_actions_run_once_per_notch_and_scrolling_options() {
    let mut r = Rig::new(vec![bind(TiltRight, "keys:A")]);
    assert_eq!(r.at(0, Event::Wheel(TiltRight, 60)), Decision { swallow: true, out: vec![] });
    assert_eq!(r.at(1, Event::Wheel(TiltRight, 60)).out.len(), 2);
    r.s.invert_vertical = true;
    r.s.scroll_speed = 3;
    assert_eq!(r.at(2, Event::Wheel(WheelDown, 120)).out, [Out::Wheel { horizontal: false, delta: 360 }]);
}

/// Random presses, releases, table changes and release-alls: what we press we also release,
/// and a release is swallowed exactly when its press was.
#[test]
fn nothing_stays_pressed() {
    let actions = [
        "disable",
        "click:left",
        "click:x1",
        "keys:Ctrl+C",
        "hold:Ctrl+Shift",
        "toggle:Shift",
        "repeat:20:A",
        "layer:2",
        "layer:3",
        "scroll:up",
        "seq:A",
        "hold:Ctrl",
    ];
    let mut seed = 0x2545_F491_4F6C_DD1D_u64;
    let mut random = move |n: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % n
    };
    for _ in 0..3000 {
        let tables: Vec<Table> = (0..3)
            .map(|_| {
                let mut c = Config::default();
                for layer in &mut c.default.layers {
                    for control in Control::ALL.into_iter().filter(|c| !c.is_wheel()) {
                        if random(3) == 0 {
                            continue;
                        }
                        let mut pick = || act(actions[random(actions.len() as u64) as usize]);
                        let mut e = Entry { tap: pick(), ..Entry::new("", control) };
                        let extra = pick();
                        let other = Control::ALL[random(9) as usize];
                        match random(4) {
                            0 => e.hold = extra,
                            1 => e.chords = vec![(other, "keys:Alt".parse().unwrap())],
                            2 => e.move_scroll = true,
                            _ => {}
                        }
                        layer.push(e);
                    }
                }
                c.table(None, "")
            })
            .collect();
        let settings = Settings { tap_hold_ms: 100, hold_cap_ms: 1000, ..Settings::default() };
        let (mut m, mut ledger) = (Machine::default(), Ledger::default());
        let mut pressed = [None::<bool>; 9];
        let mut now = 0;
        let apply = |out: Vec<Out>, ledger: &mut Ledger| {
            for o in out {
                match o {
                    Out::Down(k) => {
                        ledger.press(k);
                    }
                    Out::Up(k) => {
                        ledger.release(k);
                    }
                    _ => {}
                }
            }
        };
        for _ in 0..80 {
            now += random(80);
            let c = Control::ALL[random(9) as usize];
            let table = match random(4) {
                3 => None,
                i => Some(&tables[i as usize]),
            };
            let event = match random(8) {
                0 => Event::Tick,
                1 => Event::Move { dx: random(100) as i32 - 50, dy: random(100) as i32 - 50 },
                2 => {
                    apply(m.release_all(), &mut ledger);
                    assert!(ledger.is_empty(), "release all left something down");
                    continue;
                }
                _ if c.is_wheel() => Event::Wheel(c, 40 + random(200) as i32),
                _ if pressed[c.index()].is_some() => Event::Up(c),
                _ => Event::Down(c),
            };
            let d = m.step(event, table, &settings, now);
            apply(d.out, &mut ledger);
            match event {
                Event::Down(c) => pressed[c.index()] = Some(d.swallow),
                Event::Up(c) => assert_eq!(pressed[c.index()].take(), Some(d.swallow), "orphan release"),
                _ => {}
            }
        }
        for c in Control::ALL {
            if pressed[c.index()].is_some() {
                apply(m.step(Event::Up(c), None, &settings, now).out, &mut ledger);
            }
        }
        // Only toggles may remain, and release all clears them.
        apply(m.release_all(), &mut ledger);
        assert!(ledger.is_empty());
    }
}
