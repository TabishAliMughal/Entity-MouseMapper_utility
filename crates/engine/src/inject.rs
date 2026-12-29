//! The only caller of `SendInput` while the engine runs, and the owner of the ledger.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use emm_core::ledger::Ledger;
use emm_core::machine::Out;
use emm_core::{Control, Key, Step};
use emm_engine::win::{elevated_by_uac, wide};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC,
    MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP,
    MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_WHEEL, MOUSEEVENTF_XDOWN,
    MOUSEEVENTF_XUP, MOUSEINPUT, MapVirtualKeyW, SendInput,
};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

/// Marks our own input in `dwExtraInfo`, so the hook lets it through.
pub const TAG: usize = 0x454D_4D01;

pub enum Msg {
    Out(Vec<Out>),
    ReleaseAll,
    /// Send the last releases again: an elevated window may have swallowed them.
    Resend,
    /// A tagged one pixel move the hook swallows, to see whether it is still there.
    Ping,
    Quit,
}

static LEDGER: Mutex<Option<Ledger>> = Mutex::new(None);
/// Bumped by release all; running sequences stop when it changes.
static EPOCH: AtomicU32 = AtomicU32::new(0);

fn mouse(flags: u32, data: u32, extra: usize) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT { dx: 0, dy: 0, mouseData: data, dwFlags: flags, time: 0, dwExtraInfo: extra },
        },
    }
}

fn input(key: Key, up: bool, extra: usize) -> Option<INPUT> {
    Some(match key {
        Key::Button(control) => {
            let (down_flag, up_flag, data) = match control {
                Control::Left => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, 0),
                Control::Right => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, 0),
                Control::Middle => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, 0),
                Control::X1 => (MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, 1),
                Control::X2 => (MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, 2),
                _ => return None,
            };
            mouse(if up { up_flag } else { down_flag }, data, extra)
        }
        Key::Vk(vk) => {
            // Navigation, Windows and media keys are "extended"; without the flag they act as the numpad.
            let extended = matches!(vk, 0x21..=0x28 | 0x2C..=0x2E | 0x5B..=0x5D | 0xA6..=0xB7);
            let flags = if up { KEYEVENTF_KEYUP } else { 0 } | if extended { KEYEVENTF_EXTENDEDKEY } else { 0 };
            // SAFETY: takes no pointers.
            let scan = unsafe { MapVirtualKeyW(u32::from(vk), MAPVK_VK_TO_VSC) } as u16;
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT { wVk: vk, wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: extra },
                },
            }
        }
    })
}

pub fn send(inputs: &[INPUT]) {
    if !inputs.is_empty() {
        // SAFETY: the pointer and length describe `inputs`, and the size is that of one INPUT.
        unsafe { SendInput(inputs.len() as u32, inputs.as_ptr(), size_of::<INPUT>() as i32) };
    }
}

pub fn send_button(control: Control, up: bool, extra: usize) {
    send(&input(Key::Button(control), up, extra).into_iter().collect::<Vec<_>>());
}

pub fn send_wheel(horizontal: bool, delta: i32, extra: usize) {
    send(&[mouse(if horizontal { MOUSEEVENTF_HWHEEL } else { MOUSEEVENTF_WHEEL }, delta as u32, extra)]);
}

/// Windows does not tell hooks about a move by nothing, so this one is a pixel; the hook stops it.
pub fn send_ping(extra: usize) {
    let mut one = mouse(MOUSEEVENTF_MOVE, 0, extra);
    one.Anonymous.mi.dx = 1;
    send(&[one]);
}

fn ledger<T>(f: impl FnOnce(&mut Ledger) -> T) -> T {
    let mut guard = LEDGER.lock().unwrap_or_else(PoisonError::into_inner);
    f(guard.get_or_insert_default())
}

fn releases(keys: &[Key]) -> Vec<INPUT> {
    keys.iter().filter_map(|&k| input(k, true, TAG)).collect()
}

/// For exit, panic and the watchdog: releases from the calling thread without waiting for anything.
pub fn release_now() {
    if let Ok(mut guard) = LEDGER.try_lock()
        && let Some(ledger) = guard.as_mut()
    {
        send(&releases(&ledger.release_all()));
    }
}

fn run(target: &str, args: &str) {
    // An elevated engine hands the launch to the Explorer shell so the program is not elevated.
    if elevated_by_uac() {
        let explorer = std::env::var_os("SystemRoot").map(std::path::PathBuf::from).unwrap_or_default();
        if !args.is_empty() {
            crate::log::write("run: arguments are not passed on in the administrator mode");
        }
        if std::process::Command::new(explorer.join("explorer.exe")).arg(target).spawn().is_err() {
            crate::log::write("run: could not start the Explorer shell");
        }
        return;
    }
    let (verb, target, args) = (wide("open"), wide(target), wide(args));
    // SAFETY: all strings end in NUL and outlive the call.
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            target.as_ptr(),
            args.as_ptr(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    if result as usize <= 32 {
        crate::log::write("run: Windows could not open the target");
    }
}

fn sequence(steps: Vec<Step>, queue: SyncSender<Msg>) {
    let epoch = EPOCH.load(Ordering::SeqCst);
    std::thread::spawn(move || {
        let mut held: Vec<Key> = Vec::new();
        for step in steps {
            if EPOCH.load(Ordering::SeqCst) != epoch {
                return;
            }
            let out = match step {
                Step::Wait(ms) => {
                    std::thread::sleep(Duration::from_millis(u64::from(ms)));
                    continue;
                }
                Step::Press(k) => {
                    held.push(k);
                    vec![Out::Down(k)]
                }
                Step::Release(k) => {
                    let Some(i) = held.iter().rposition(|&h| h == k) else { continue };
                    held.remove(i);
                    vec![Out::Up(k)]
                }
                Step::Tap(keys) => {
                    keys.iter().map(|&k| Out::Down(k)).chain(keys.iter().rev().map(|&k| Out::Up(k))).collect()
                }
            };
            if queue.send(Msg::Out(out)).is_err() {
                return;
            }
        }
        // A sequence leaves nothing pressed.
        let _ = queue.send(Msg::Out(held.into_iter().rev().map(Out::Up).collect()));
    });
}

fn worker(receiver: Receiver<Msg>, queue: SyncSender<Msg>) {
    let mut last_released = Vec::new();
    for message in receiver {
        match message {
            Msg::Out(outputs) => {
                let mut inputs = Vec::new();
                for out in outputs {
                    match out {
                        Out::Down(k) => {
                            if ledger(|l| l.press(k)) {
                                inputs.extend(input(k, false, TAG));
                            }
                        }
                        Out::Up(k) => {
                            if ledger(|l| l.release(k)) {
                                inputs.extend(input(k, true, TAG));
                            }
                        }
                        Out::Wheel { horizontal, delta } => {
                            send(&std::mem::take(&mut inputs));
                            send_wheel(horizontal, delta, TAG);
                        }
                        Out::Sequence(steps) => sequence(steps, queue.clone()),
                        Out::Run { target, args } => run(&target, &args),
                    }
                }
                send(&inputs);
            }
            Msg::ReleaseAll => {
                EPOCH.fetch_add(1, Ordering::SeqCst);
                let keys = ledger(Ledger::release_all);
                send(&releases(&keys));
                if !keys.is_empty() {
                    last_released = keys;
                }
            }
            Msg::Resend => send(&releases(&std::mem::take(&mut last_released))),
            Msg::Ping => send_ping(TAG),
            Msg::Quit => break,
        }
    }
    release_now();
}

pub fn start() -> (SyncSender<Msg>, JoinHandle<()>) {
    let (queue, receiver) = sync_channel(256);
    let again = queue.clone();
    (queue, std::thread::spawn(move || worker(receiver, again)))
}
