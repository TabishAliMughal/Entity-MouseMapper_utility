//! emm-ui: the settings window.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod shell;
mod system;
mod theme;
mod view;

use gpui_kit::component::TitleBar;
use gpui_kit::*;

fn main() {
    gpui_kit::application().with_assets(gpui_kit::assets::AllAssets).run(|cx| {
        gpui_kit::init(cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(None, size(px(1100.), px(760.)), cx)),
            window_min_size: Some(size(px(860.), px(560.))),
            ..TitleBar::window_options()
        };
        gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| view::View::new(window, cx)))
            .detach_and_log_err(cx);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                shell::test_mode(0);
                cx.quit();
            }
        })
        .detach();
    });
}
