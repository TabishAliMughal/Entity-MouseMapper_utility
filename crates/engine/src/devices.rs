//! The mice Windows reports through Raw Input.

use std::ffi::c_void;

use emm_core::Control;

use windows_sys::Win32::Devices::HumanInterfaceDevice::HidD_GetProductString;
use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
use windows_sys::Win32::Storage::FileSystem::{CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING};
use windows_sys::Win32::UI::Input::{
    GetRawInputDeviceInfoW, GetRawInputDeviceList, RAWINPUTDEVICELIST, RID_DEVICE_INFO, RIDI_DEVICEINFO,
    RIDI_DEVICENAME, RIM_TYPEMOUSE,
};

use crate::win::{Handle, from_wide};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mouse {
    /// The Raw Input handle, valid until the device is removed.
    pub handle: isize,
    /// `VVVV:PPPP` or the hardware name. Identical mice share settings.
    pub id: String,
    pub name: String,
    /// As the driver reports it; a press is the proof.
    pub buttons: u32,
    pub tilt: bool,
}

/// `VVVV:PPPP` from a device path; for built-in HID devices without one, such as `ELAN0709`, that
/// hardware name. `None` for virtual devices.
pub fn id_of(path: &str) -> Option<String> {
    let upper = path.to_ascii_uppercase();
    // USB paths say `VID_046D&PID_C52B`, Bluetooth ones `VID&02046D_PID&B023`.
    let after = |tag: &str, separator: char| {
        let rest = &upper[upper.find(tag)? + tag.len()..];
        let rest = rest.strip_prefix(separator)?;
        let hex: String = rest.chars().take_while(char::is_ascii_hexdigit).collect();
        (hex.len() >= 4).then(|| hex[hex.len() - 4..].to_owned())
    };
    let pair = |separator| Some(format!("{}:{}", after("VID", separator)?, after("PID", separator)?));
    pair('_').or_else(|| pair('&')).or_else(|| {
        let name = upper.split_once("HID#")?.1.split(['&', '#']).next()?;
        (!name.is_empty()).then(|| name.to_owned())
    })
}

fn product_name(path: &[u16]) -> Option<String> {
    // SAFETY: `path` is NUL terminated. No read or write access is needed to ask for the name,
    // but sharing flags must allow the mouse's owner.
    let handle = unsafe {
        CreateFileW(
            path.as_ptr(),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            std::ptr::null(),
            OPEN_EXISTING,
            0,
            std::ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return None;
    }
    let handle = Handle(handle);
    let mut name = [0_u16; 128];
    // SAFETY: the buffer holds the number of bytes offered.
    let ok = unsafe { HidD_GetProductString(handle.0, name.as_mut_ptr().cast(), size_of_val(&name) as u32) };
    let name = from_wide(&name).trim().to_owned();
    (ok && !name.is_empty()).then_some(name)
}

pub fn list() -> Vec<Mouse> {
    let size = size_of::<RAWINPUTDEVICELIST>() as u32;
    let mut count = 0;
    // SAFETY: a null buffer asks for the count only.
    unsafe { GetRawInputDeviceList(std::ptr::null_mut(), &mut count, size) };
    let mut devices = vec![RAWINPUTDEVICELIST::default(); count as usize + 4];
    count = devices.len() as u32;
    // SAFETY: the buffer holds `count` entries of `size` bytes.
    let written = unsafe { GetRawInputDeviceList(devices.as_mut_ptr(), &mut count, size) };
    if written == u32::MAX {
        return Vec::new();
    }
    devices.truncate(written as usize);
    devices
        .iter()
        .filter(|d| d.dwType == RIM_TYPEMOUSE)
        .filter_map(|d| {
            let mut path = [0_u16; 512];
            let mut length = path.len() as u32;
            // SAFETY: for RIDI_DEVICENAME the size is in characters, and `path` holds that many.
            let got = unsafe {
                GetRawInputDeviceInfoW(d.hDevice, RIDI_DEVICENAME, path.as_mut_ptr().cast::<c_void>(), &mut length)
            };
            if got == u32::MAX || got == 0 {
                return None;
            }
            let id = id_of(&from_wide(&path))?;
            let mut info = RID_DEVICE_INFO { cbSize: size_of::<RID_DEVICE_INFO>() as u32, ..Default::default() };
            let mut bytes = info.cbSize;
            // SAFETY: `info` is a RID_DEVICE_INFO with cbSize set, of the byte size offered.
            let got = unsafe { GetRawInputDeviceInfoW(d.hDevice, RIDI_DEVICEINFO, (&raw mut info).cast(), &mut bytes) };
            if got == u32::MAX {
                return None;
            }
            // SAFETY: the type is RIM_TYPEMOUSE, so the mouse member is the one filled in.
            let mouse = unsafe { info.Anonymous.mouse };
            Some(Mouse {
                handle: d.hDevice as isize,
                name: product_name(&path).unwrap_or_else(|| format!("Mouse {id}")),
                id,
                buttons: mouse.dwNumberOfButtons,
                tilt: mouse.fHasHorizontalWheel != 0,
            })
        })
        .collect()
}

impl Mouse {
    /// The controls to offer: what the driver reports, plus what was seen being pressed.
    pub fn controls(&self, learned: &[Control]) -> Vec<Control> {
        Control::ALL
            .into_iter()
            .filter(|c| {
                learned.contains(c)
                    || match c {
                        Control::Middle => self.buttons >= 3,
                        Control::X1 => self.buttons >= 4,
                        Control::X2 => self.buttons >= 5,
                        Control::TiltLeft | Control::TiltRight => self.tilt,
                        _ => true,
                    }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::id_of;

    #[test]
    fn controls_follow_the_report_and_what_was_pressed() {
        use emm_core::Control;
        let mouse = super::Mouse { handle: 0, id: String::new(), name: String::new(), buttons: 3, tilt: false };
        assert_eq!(mouse.controls(&[]).len(), 5);
        assert!(mouse.controls(&[Control::X2]).contains(&Control::X2));
    }

    #[test]
    #[ignore = "prints the mice attached to this machine; read only"]
    fn print_attached_mice() {
        for mouse in super::list() {
            println!("{mouse:?}");
        }
    }

    #[test]
    fn ids_from_paths() {
        assert_eq!(id_of(r"\\?\HID#VID_046d&PID_c52b&MI_01#7&x#{378de44c}").as_deref(), Some("046D:C52B"));
        assert_eq!(id_of(r"\\?\HID#{00001812}_Dev_VID&02046d_PID&b023_REV#9").as_deref(), Some("046D:B023"));
        assert_eq!(id_of(r"\\?\HID#ELAN0709&Col01#5&1d&0&0000#{x}").as_deref(), Some("ELAN0709"));
        // A real Bluetooth LE mouse with side buttons.
        assert_eq!(
            id_of(r"\\?\HID#{00001812-0000-1000-8000-00805f9b34fb}_Dev_VID&021235_PID&aa22_REV&0001_ed8e0e54697a#9")
                .as_deref(),
            Some("1235:AA22")
        );
        assert_eq!(id_of(r"\\?\Root#RDP_MOU#0000"), None);
    }
}
