//! emm-engine: the mouse hook, the injector, the foreground tracker and the tray icon.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod elevate;
mod hook;
mod inject;
mod log;
mod selftest;

use std::process::ExitCode;
use std::time::Duration;

/// A debug build always ends by itself, so a bug cannot keep the mouse.
const DEBUG_RUN_SECONDS: u64 = 10;

/// Ends the process from its own thread, whatever the others are doing. Windows drops the hook with it.
fn exit_after(seconds: u64) {
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(seconds));
        inject::release_now();
        std::process::exit(2);
    });
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |flag: &str| args.iter().any(|a| a == flag);
    let run_for = args.iter().position(|a| a == "--run-for").and_then(|i| args.get(i + 1)?.parse().ok());
    let default_panic = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        inject::release_now();
        log::write(&info.to_string());
        default_panic(info);
    }));
    let result = if has("--elevate-install") {
        elevate::install()
    } else if has("--elevate-remove") {
        elevate::remove()
    } else if has("--selftest") {
        exit_after(run_for.unwrap_or(5).min(30));
        selftest::run()
    } else {
        if let Some(seconds) = run_for.or(cfg!(debug_assertions).then_some(DEBUG_RUN_SECONDS)) {
            exit_after(seconds);
        }
        app::run()
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            log::write(&e);
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
