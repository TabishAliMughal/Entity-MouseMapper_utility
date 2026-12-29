//! The low-level mouse hook on its own thread. The callback only reads prepared memory and queues:
//! no disk, log, lock, process lookup or `SendInput`.

use std::cell::RefCell;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{SyncSender, channel};
use std::thread::JoinHandle;

use emm_core::Control;
use emm_core::config::{Settings, Table};
use emm_core::machine::{Event, Machine};
use windows_sys::Win32::Foundation::{LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows_sys::Win32::System::SystemInformation::GetTickCount64;
use windows_sys::Win32::System::Threading::{
    GetCurrentThread, GetCurrentThreadId, SetThreadPriority, THREAD_PRIORITY_HIGHEST,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetCursorPos, GetMessageW, HHOOK, KillTimer, LLMHF_INJECTED, MSG, MSLLHOOKSTRUCT,
    PM_NOREMOVE, PeekMessageW, PostThreadMessageW, SetTimer, SetWindowsHookExW, UnhookWindowsHookEx, WH_MOUSE_LL,
    WM_APP, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEHWHEEL, WM_MOUSEMOVE, WM_MOUSEWHEEL,
    WM_QUIT, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_TIMER, WM_XBUTTONDOWN, WM_XBUTTONUP,
};

use crate::inject::{Msg, TAG};

/// Marks the input the self test makes up.
pub const SELFTEST_TAG: usize = 0x454D_4D02;

const SET: u32 = WM_APP + 1;
const RELEASE: u32 = WM_APP + 2;
const LAYER: u32 = WM_APP + 3;
const REINSTALL: u32 = WM_APP + 4;

/// What the hook works with, prepared elsewhere.
#[derive(Default)]
pub struct Active {
    /// Index 0 for any mouse, then one per detected device. Empty: remap nothing.
    pub tables: Vec<Table>,
    pub settings: Settings,
}

/// When the hook last ran, in `GetTickCount64` milliseconds.
pub static LAST_SEEN: AtomicU64 = AtomicU64::new(0);
/// Which table applies: the mouse that reported input last.
pub static DEVICE: AtomicUsize = AtomicUsize::new(0);

/// Extra buttons seen since the start, one bit per control: remapped, or left to Windows.
static REMAPPED: AtomicUsize = AtomicUsize::new(0);
static PASSED: AtomicUsize = AtomicUsize::new(0);

/// Only atomics: this runs in the callback.
fn note(event: Event, swallowed: bool) {
    if let Event::Down(control @ (Control::Middle | Control::X1 | Control::X2)) = event {
        let seen = if swallowed { &REMAPPED } else { &PASSED };
        seen.fetch_or(1 << control.index(), Ordering::Relaxed);
    }
}

/// Lines for the log about buttons not yet reported; `logged` keeps what was.
pub fn new_presses(logged: &mut [usize; 2]) -> Vec<String> {
    let kinds = [(&REMAPPED, "remapped"), (&PASSED, "passed through unchanged")];
    let mut lines = Vec::new();
    for ((seen, what), logged) in kinds.into_iter().zip(logged) {
        let new = seen.load(Ordering::Relaxed) & !*logged;
        *logged |= new;
        lines.extend(
            Control::ALL
                .into_iter()
                .filter(|c| new & (1 << c.index()) != 0)
                .map(|c| format!("{} pressed: {what}", c.label())),
        );
    }
    lines
}

/// Collected by the self test.
#[derive(Default)]
pub struct Trace {
    /// Our own injected input: window message and virtual key or mouse data.
    pub ours: Vec<(u32, u32)>,
    pub made_up: usize,
    pub micros: Vec<u64>,
}

struct Context {
    machine: Machine,
    active: Box<Active>,
    queue: SyncSender<Msg>,
    timer: usize,
    trace: Option<Trace>,
    hook: HHOOK,
}

thread_local! {
    static CONTEXT: RefCell<Option<Context>> = const { RefCell::new(None) };
}

fn now() -> u64 {
    // SAFETY: takes no arguments.
    unsafe { GetTickCount64() }
}

fn counter() -> i64 {
    let mut value = 0;
    // SAFETY: `value` is valid for writes.
    unsafe { QueryPerformanceCounter(&mut value) };
    value
}

fn event(message: u32, info: &MSLLHOOKSTRUCT) -> Option<Event> {
    let high = (info.mouseData >> 16) as u16;
    let x = if high == 1 { Control::X1 } else { Control::X2 };
    let wheel = |positive, negative| {
        let delta = i32::from(high as i16);
        Some(Event::Wheel(if delta > 0 { positive } else { negative }, delta.abs()))
    };
    Some(match message {
        WM_LBUTTONDOWN => Event::Down(Control::Left),
        WM_LBUTTONUP => Event::Up(Control::Left),
        WM_RBUTTONDOWN => Event::Down(Control::Right),
        WM_RBUTTONUP => Event::Up(Control::Right),
        WM_MBUTTONDOWN => Event::Down(Control::Middle),
        WM_MBUTTONUP => Event::Up(Control::Middle),
        WM_XBUTTONDOWN => Event::Down(x),
        WM_XBUTTONUP => Event::Up(x),
        WM_MOUSEWHEEL => wheel(Control::WheelUp, Control::WheelDown)?,
        WM_MOUSEHWHEEL => wheel(Control::TiltRight, Control::TiltLeft)?,
        WM_MOUSEMOVE => {
            let mut at = POINT { x: 0, y: 0 };
            // SAFETY: `at` is valid for writes.
            unsafe { GetCursorPos(&mut at) };
            Event::Move { dx: info.pt.x - at.x, dy: info.pt.y - at.y }
        }
        _ => return None,
    })
}

impl Context {
    fn step(&mut self, event: Event) -> bool {
        let tables = &self.active.tables;
        let table = tables.get(DEVICE.load(Ordering::Relaxed)).or_else(|| tables.first());
        let decision = self.machine.step(event, table, &self.active.settings, now());
        if !decision.out.is_empty() && self.queue.try_send(Msg::Out(decision.out)).is_err() {
            // The injector is stuck or gone: forget everything and let the mouse be a mouse.
            self.machine = Machine::default();
            let _ = self.queue.try_send(Msg::ReleaseAll);
            return false;
        }
        self.set_timer();
        decision.swallow
    }

    /// The timer runs only while a button is waiting for time to pass.
    fn set_timer(&mut self) {
        let needed = self.machine.needs_tick();
        if needed && self.timer == 0 {
            // SAFETY: a thread timer without callback; its messages arrive in this thread's loop.
            self.timer = unsafe { SetTimer(std::ptr::null_mut(), 0, 15, None) };
        } else if !needed && self.timer != 0 {
            // SAFETY: the timer was created by this thread above.
            unsafe { KillTimer(std::ptr::null_mut(), self.timer) };
            self.timer = 0;
        }
    }

    fn release_all(&mut self) {
        let _ = self.machine.release_all();
        let _ = self.queue.try_send(Msg::ReleaseAll);
    }

    /// Whether to swallow the event.
    fn handle(&mut self, message: u32, info: &MSLLHOOKSTRUCT) -> bool {
        if let Some(trace) = &mut self.trace {
            // Self test: only input we made up is touched, and all of it stops here.
            match info.dwExtraInfo {
                TAG => {
                    let key = if message >= WM_MOUSEMOVE { info.mouseData } else { 0 };
                    trace.ours.push((message, key));
                    return true;
                }
                SELFTEST_TAG => {
                    trace.made_up += 1;
                    let start = counter();
                    if message != WM_MOUSEMOVE
                        && let Some(e) = event(message, info)
                    {
                        self.step(e);
                    }
                    let mut per_second = 1;
                    // SAFETY: `per_second` is valid for writes.
                    unsafe { QueryPerformanceFrequency(&mut per_second) };
                    let micros = (counter() - start) * 1_000_000 / per_second;
                    if let Some(trace) = &mut self.trace {
                        trace.micros.push(micros as u64);
                    }
                    return true;
                }
                _ => return false,
            }
        }
        // Our ping: seeing it was the point.
        if info.dwExtraInfo == TAG && message == WM_MOUSEMOVE {
            return true;
        }
        if info.dwExtraInfo == TAG {
            return false;
        }
        let Some(event) = event(message, info) else { return false };
        let ignored = info.flags & LLMHF_INJECTED != 0 && !self.active.settings.remap_injected;
        let swallow = !ignored && self.step(event);
        note(event, swallow);
        swallow
    }
}

unsafe extern "system" fn callback(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == 0 {
        LAST_SEEN.store(now(), Ordering::Relaxed);
        // SAFETY: for a mouse hook with code 0, lparam points to a MSLLHOOKSTRUCT for this call.
        let info = unsafe { &*(lparam as *const MSLLHOOKSTRUCT) };
        let swallow = CONTEXT.with(|c| {
            c.try_borrow_mut().ok().and_then(|mut c| c.as_mut().map(|c| c.handle(wparam as u32, info))).unwrap_or(false)
        });
        if swallow {
            return 1;
        }
    }
    // SAFETY: passes on the arguments we were given; the hook handle is ignored by Windows.
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) }
}

fn install() -> HHOOK {
    // SAFETY: the callback has the required signature and lives as long as the program.
    unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(callback), GetModuleHandleW(std::ptr::null()), 0) }
}

fn with_context(f: impl FnOnce(&mut Context)) {
    CONTEXT.with(|c| {
        if let Some(context) = c.borrow_mut().as_mut() {
            f(context);
        }
    });
}

pub struct Hook {
    thread_id: u32,
    thread: JoinHandle<Option<Trace>>,
}

impl Hook {
    pub fn start(queue: SyncSender<Msg>, active: Active, selftest: bool) -> Result<Self, String> {
        let (ready, started) = channel();
        let thread = std::thread::spawn(move || {
            let mut message = MSG::default();
            // SAFETY: creates this thread's message queue before anyone posts to it, then raises
            // the priority of this same thread.
            let thread_id = unsafe {
                PeekMessageW(&mut message, std::ptr::null_mut(), 0, 0, PM_NOREMOVE);
                SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
                GetCurrentThreadId()
            };
            let hook = install();
            CONTEXT.set(Some(Context {
                machine: Machine::default(),
                active: Box::new(active),
                queue,
                timer: 0,
                trace: selftest.then(Trace::default),
                hook,
            }));
            let _ = ready.send((thread_id, !hook.is_null()));
            // SAFETY: `message` is valid for writes; a null window takes this thread's messages.
            while unsafe { GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) } > 0 {
                match message.message {
                    SET => {
                        // SAFETY: the pointer came from `Box::into_raw` in `set` and is taken once.
                        let active = unsafe { Box::from_raw(message.lParam as *mut Active) };
                        with_context(|c| c.active = active);
                    }
                    RELEASE => with_context(Context::release_all),
                    LAYER => with_context(|c| c.machine.toggle_layer(message.wParam)),
                    REINSTALL => with_context(|c| {
                        c.release_all();
                        // SAFETY: the handle is the one we installed, or already removed by Windows.
                        unsafe { UnhookWindowsHookEx(c.hook) };
                        c.hook = install();
                    }),
                    WM_TIMER => with_context(|c| {
                        c.step(Event::Tick);
                    }),
                    // SAFETY: `message` was filled by GetMessageW.
                    _ => unsafe {
                        DispatchMessageW(&message);
                    },
                }
            }
            let mut trace = None;
            with_context(|c| {
                c.release_all();
                // SAFETY: as above.
                unsafe { UnhookWindowsHookEx(c.hook) };
                trace = c.trace.take();
            });
            trace
        });
        match started.recv() {
            Ok((thread_id, true)) => Ok(Self { thread_id, thread }),
            _ => Err("Windows refused the mouse hook".into()),
        }
    }

    fn post(&self, message: u32, wparam: usize, lparam: isize) -> bool {
        // SAFETY: posting passes values only; a finished thread just makes it fail.
        unsafe { PostThreadMessageW(self.thread_id, message, wparam, lparam) != 0 }
    }

    pub fn set(&self, active: Active) {
        let pointer = Box::into_raw(Box::new(active));
        if !self.post(SET, 0, pointer as isize) {
            // SAFETY: the message was not queued, so the box is still ours.
            drop(unsafe { Box::from_raw(pointer) });
        }
    }

    pub fn release_all(&self) {
        self.post(RELEASE, 0, 0);
    }

    pub fn toggle_layer(&self, layer: usize) {
        self.post(LAYER, layer, 0);
    }

    pub fn reinstall(&self) {
        self.post(REINSTALL, 0, 0);
    }

    pub fn stop(self) -> Option<Trace> {
        self.post(WM_QUIT, 0, 0);
        self.thread.join().ok().flatten()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_extra_button_is_reported_once() {
        let mut logged = [0; 2];
        note(Event::Down(Control::Left), false);
        note(Event::Down(Control::X1), true);
        note(Event::Down(Control::X2), false);
        assert_eq!(new_presses(&mut logged).len(), 2);
        note(Event::Down(Control::X1), true);
        assert!(new_presses(&mut logged).is_empty());
    }
}
