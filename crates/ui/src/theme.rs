//! Light and dark following Windows, translucent layers over Mica, and high contrast.

use gpui_kit::component::{Theme, ThemeColor, ThemeMode};
use gpui_kit::*;
use windows_sys::Win32::Graphics::Dwm::DwmGetColorizationColor;

use crate::system::{Contrast, System};

fn system_accent() -> Option<u32> {
    let (mut color, mut opaque) = (0, 0);
    // SAFETY: both pointers are valid for writes for the length of the call.
    let status = unsafe { DwmGetColorizationColor(&raw mut color, &raw mut opaque) };
    (status == 0).then_some(color & 0xff_ffff)
}

fn luminance(color: u32) -> u32 {
    let [_, r, g, b] = color.to_be_bytes().map(u32::from);
    (r * 299 + g * 587 + b * 114) / 1000
}

/// Moves a colour towards white or black until it stands out from the surface behind it.
fn readable(mut color: u32, dark: bool) -> u32 {
    for _ in 0..16 {
        let [_, r, g, b] = color.to_be_bytes().map(u32::from);
        let [r, g, b] = if dark && luminance(color) < 140 {
            [r, g, b].map(|c| (c + (255 - c) / 6 + 1).min(255))
        } else if !dark && luminance(color) > 110 {
            [r, g, b].map(|c| c * 5 / 6)
        } else {
            break;
        };
        color = (r << 16) | (g << 8) | b;
    }
    color
}

pub fn apply(system: &System, cx: &mut App) {
    cx.set_reduce_motion(!system.animations);
    let dark = system.contrast.map_or(system.dark, |c| luminance(c.window) < 128);
    Theme::change(if dark { ThemeMode::Dark } else { ThemeMode::Light }, None, cx);
    let c = |hex: u32| -> Hsla { rgb(hex).into() };
    let pick = |d: u32, l: u32| c(if dark { d } else { l });
    let glass = system.glass();
    let through = |color: Hsla, opacity: f32| if glass { color.opacity(opacity) } else { color };
    // The tokens of WindowsGlassStandard.md.
    let surface = pick(0x151c2f, 0xffffff);
    let text = pick(0xe8edf7, 0x0f172a);
    let muted = pick(0xb6c2da, 0x43506a);
    let border = pick(0x333b52, 0xd5dbe7);
    let hover = pick(0x28324e, 0xe7ecf6);
    let accent_value = readable(system_accent().unwrap_or(0x0067c0), dark);
    let accent = c(accent_value);
    let on_accent = c(if luminance(accent_value) > 140 { 0x101010 } else { 0xffffff });
    Theme::update(cx, |theme| {
        theme.font_family = "Segoe UI".into();
        theme.radius = px(10.);
        let t = &mut theme.colors;
        t.background = through(surface, if dark { 0.66 } else { 0.70 });
        t.foreground = text;
        t.muted = hover;
        t.muted_foreground = muted;
        t.border = border;
        t.input = border;
        t.popover = through(surface, if dark { 0.94 } else { 0.92 }).alpha(if dark { 0.94 } else { 0.92 });
        t.popover_foreground = text;
        t.title_bar = through(surface, 0.3);
        t.title_bar_border = through(border, 0.);
        t.sidebar = through(surface, 0.4);
        t.secondary = surface;
        t.secondary_hover = hover;
        t.secondary_active = hover;
        t.secondary_foreground = text;
        t.accent = hover;
        t.accent_foreground = text;
        t.primary = accent;
        t.primary_hover = accent.opacity(0.9);
        t.primary_active = accent.opacity(0.8);
        t.primary_foreground = on_accent;
        t.button_primary = accent;
        t.button_primary_hover = accent.opacity(0.9);
        t.button_primary_active = accent.opacity(0.8);
        t.button_primary_foreground = on_accent;
        t.ring = accent;
        t.caret = accent;
        t.selection = accent.opacity(0.3);
        t.danger = pick(0xff99a4, 0xc42b1c);
        if let Some(contrast) = system.contrast {
            high_contrast(t, contrast);
        }
    });
}

/// Flat surfaces in the colours Windows gives.
fn high_contrast(t: &mut ThemeColor, c: Contrast) {
    let [window, text, highlight, highlight_text, gray] =
        [c.window, c.text, c.highlight, c.highlight_text, c.gray].map(|hex| Hsla::from(rgb(hex)));
    for surface in [&mut t.background, &mut t.muted, &mut t.popover, &mut t.title_bar, &mut t.sidebar, &mut t.secondary]
    {
        *surface = window;
    }
    for chosen in [&mut t.accent, &mut t.secondary_hover, &mut t.secondary_active, &mut t.selection] {
        *chosen = highlight.opacity(0.35);
    }
    for words in [
        &mut t.foreground,
        &mut t.popover_foreground,
        &mut t.secondary_foreground,
        &mut t.accent_foreground,
        &mut t.danger,
        &mut t.muted_foreground,
        &mut t.caret,
    ] {
        *words = text;
    }
    for line in [&mut t.border, &mut t.input, &mut t.title_bar_border] {
        *line = gray;
    }
    for mark in [
        &mut t.primary,
        &mut t.primary_hover,
        &mut t.primary_active,
        &mut t.button_primary,
        &mut t.button_primary_hover,
        &mut t.button_primary_active,
        &mut t.ring,
    ] {
        *mark = highlight;
    }
    t.primary_foreground = highlight_text;
    t.button_primary_foreground = highlight_text;
}
