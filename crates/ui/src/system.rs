//! What Windows says about how windows may look. Taken from Entity SQL Viewer.

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
use windows_sys::Win32::Graphics::Gdi::{
    COLOR_GRAYTEXT, COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT, COLOR_WINDOW, COLOR_WINDOWTEXT, GetSysColor,
};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegGetValueW,
};
use windows_sys::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    SPI_GETCLIENTAREAANIMATION, SPI_GETHIGHCONTRAST, SystemParametersInfoW,
};

/// The first Windows 11 build with a system backdrop a window can ask for.
const BACKDROP_BUILD: u32 = 22621;

/// The colours of a high contrast theme, `0xrrggbb`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Contrast {
    pub window: u32,
    pub text: u32,
    pub highlight: u32,
    pub highlight_text: u32,
    pub gray: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct System {
    pub build: u32,
    /// "Transparency effects" in Settings, Personalisation, Colours.
    pub transparency: bool,
    /// "Animation effects" in Settings, Accessibility, Visual effects.
    pub animations: bool,
    pub contrast: Option<Contrast>,
    /// The "app mode" of Windows.
    pub dark: bool,
}

impl System {
    pub fn read() -> Self {
        let system = Self {
            build: build().unwrap_or(0),
            // Missing means the Windows default: on.
            transparency: dword(
                HKEY_CURRENT_USER,
                r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
                "EnableTransparency",
            )
            .is_none_or(|v| v != 0),
            animations: animations(),
            contrast: contrast(),
            dark: dword(
                HKEY_CURRENT_USER,
                r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
                "AppsUseLightTheme",
            ) == Some(0),
        };
        #[cfg(debug_assertions)]
        let system = simulated(system);
        system
    }

    /// Whether the window may let the desktop show through, given what the user chose.
    pub fn glass(&self) -> bool {
        self.build >= BACKDROP_BUILD && self.transparency && self.contrast.is_none()
    }
}

/// Debug builds can try the fallbacks without changing the settings of the whole computer:
/// `EMM_LOOK=contrast,opaque,still,win10,dark,light`.
#[cfg(debug_assertions)]
fn simulated(mut system: System) -> System {
    for word in std::env::var("EMM_LOOK").unwrap_or_default().split(',') {
        match word {
            "opaque" => system.transparency = false,
            "still" => system.animations = false,
            "dark" => system.dark = true,
            "light" => system.dark = false,
            "win10" => system.build = 19045,
            "contrast" => {
                system.contrast = Some(Contrast {
                    window: 0,
                    text: 0xffffff,
                    highlight: 0x1aebff,
                    highlight_text: 0,
                    gray: 0x3ff23f,
                });
            }
            _ => {}
        }
    }
    system
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn dword(root: HKEY, key: &str, name: &str) -> Option<u32> {
    let (key, name) = (wide(key), wide(name));
    let (mut value, mut size) = (0_u32, 4_u32);
    // SAFETY: both strings end in NUL and outlive the call; `value` holds the `size` bytes offered.
    let status = unsafe {
        RegGetValueW(
            root,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&raw mut value).cast(),
            &raw mut size,
        )
    };
    (status == 0).then_some(value)
}

fn build() -> Option<u32> {
    let key = wide(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion");
    let name = wide("CurrentBuildNumber");
    let mut text = [0_u16; 16];
    let mut size = size_of_val(&text) as u32;
    // SAFETY: both strings end in NUL and outlive the call; `text` holds the `size` bytes offered.
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            text.as_mut_ptr().cast(),
            &raw mut size,
        )
    };
    let length = text.iter().position(|&c| c == 0).unwrap_or(text.len());
    (status == 0).then(|| String::from_utf16_lossy(&text[..length]).parse().ok())?
}

fn animations() -> bool {
    let mut on = 1_i32;
    // SAFETY: this query writes one BOOL, which `on` is.
    let ok = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut on).cast(), 0) };
    ok == 0 || on != 0
}

fn contrast() -> Option<Contrast> {
    let size = size_of::<HIGHCONTRASTW>() as u32;
    let mut info = HIGHCONTRASTW { cbSize: size, dwFlags: 0, lpszDefaultScheme: std::ptr::null_mut() };
    // SAFETY: `info` is a HIGHCONTRASTW of the size passed, as this query requires.
    let ok = unsafe { SystemParametersInfoW(SPI_GETHIGHCONTRAST, size, (&raw mut info).cast(), 0) };
    (ok != 0 && info.dwFlags & HCF_HIGHCONTRASTON != 0).then(|| Contrast {
        window: sys_color(COLOR_WINDOW),
        text: sys_color(COLOR_WINDOWTEXT),
        highlight: sys_color(COLOR_HIGHLIGHT),
        highlight_text: sys_color(COLOR_HIGHLIGHTTEXT),
        gray: sys_color(COLOR_GRAYTEXT),
    })
}

fn sys_color(index: i32) -> u32 {
    // SAFETY: takes no pointers; an unknown index gives zero.
    rgb_of(unsafe { GetSysColor(index) })
}

/// A `COLORREF` is `0x00bbggrr`.
fn rgb_of(color: u32) -> u32 {
    color.swap_bytes() >> 8
}

/// The backdrop and the window frame take this colour mode instead of the one of Windows.
pub fn set_dark_frame(window: HWND, dark: bool) {
    let value = i32::from(dark);
    // SAFETY: the attribute is a BOOL of the size passed; a stale window or an older Windows
    // only makes the call fail, which leaves the frame as it was.
    unsafe {
        DwmSetWindowAttribute(window, DWMWA_USE_IMMERSIVE_DARK_MODE as u32, (&raw const value).cast(), 4);
    }
}

#[cfg(test)]
mod tests {
    use super::{Contrast, System, rgb_of};

    #[test]
    fn glass_needs_windows_11_transparency_and_normal_contrast() {
        let on = System { build: 26100, transparency: true, animations: true, contrast: None, dark: false };
        assert!(on.glass());
        assert!(!System { build: 19045, ..on }.glass());
        assert!(!System { transparency: false, ..on }.glass());
        let contrast = Contrast { window: 0, text: 1, highlight: 2, highlight_text: 3, gray: 4 };
        assert!(!System { contrast: Some(contrast), ..on }.glass());
    }

    #[test]
    fn colorrefs_are_turned_around() {
        assert_eq!(rgb_of(0x00_33_22_11), 0x11_22_33);
    }
}
