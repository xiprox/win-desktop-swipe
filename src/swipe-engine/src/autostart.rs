//! "Start with Windows": a value under the current user's Run key that starts this program in
//! the tray.

use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_SZ, RRF_RT_REG_SZ, RegCloseKey, RegDeleteValueW,
    RegGetValueW, RegOpenKeyExW, RegSetValueExW,
};
use windows::core::HSTRING;

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const VALUE: &str = crate::APP_NAME;
/// The argument the Run value passes, so a start at login opens no window.
pub const BACKGROUND_ARG: &str = "--background";

pub fn is_enabled() -> bool {
    has_value(VALUE)
}

fn has_value(name: &str) -> bool {
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(RUN),
            &HSTRING::from(name),
            RRF_RT_REG_SZ,
            None,
            None,
            None,
        )
        .is_ok()
    }
}

/// Moves a Start with Windows entry made under one of the app's old names to the current name,
/// pointing at this program.
pub fn migrate() {
    for old in crate::OLD_APP_NAMES {
        if !has_value(old) {
            continue;
        }
        unsafe {
            let mut key = HKEY::default();
            if RegOpenKeyExW(HKEY_CURRENT_USER, &HSTRING::from(RUN), None, KEY_SET_VALUE, &mut key)
                .is_ok()
            {
                let _ = RegDeleteValueW(key, &HSTRING::from(old));
                let _ = RegCloseKey(key);
            }
        }
        let _ = set_enabled(true);
    }
}

pub fn set_enabled(on: bool) -> Result<(), String> {
    unsafe {
        let mut key = HKEY::default();
        RegOpenKeyExW(HKEY_CURRENT_USER, &HSTRING::from(RUN), None, KEY_SET_VALUE, &mut key)
            .ok()
            .map_err(|e| e.to_string())?;
        let result = if on {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            let command = format!("\"{}\" {BACKGROUND_ARG}", exe.display());
            let wide: Vec<u16> = command.encode_utf16().chain([0]).collect();
            let bytes = std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2);
            RegSetValueExW(key, &HSTRING::from(VALUE), None, REG_SZ, Some(bytes))
        } else {
            RegDeleteValueW(key, &HSTRING::from(VALUE))
        };
        let _ = RegCloseKey(key);
        result.ok().map_err(|e| e.to_string())
    }
}
