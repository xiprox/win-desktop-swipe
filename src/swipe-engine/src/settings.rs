//! What the user chose, saved as JSON in `%APPDATA%\Windows Desktop Swipe\settings.json`.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// The slowest and fastest Speed the window offers, and its step.
pub const SPEED_MIN: f64 = 0.5;
pub const SPEED_MAX: f64 = 10.0;
pub const SPEED_STEP: f64 = 0.25;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MouseButton {
    Middle,
    Right,
    Back,
    Forward,
}

/// The button or key you hold while moving the mouse.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind")]
pub enum Trigger {
    Mouse { button: MouseButton },
    /// A key, by virtual-key code. The scan code and extended flag are what Windows reported when
    /// the key was bound; they name the key and let a tap be sent on to apps unchanged.
    Key { vk: u32, scan: u32, extended: bool },
    /// A Logitech button that Logi Options+ keeps from Windows, by Logitech control ID (CID),
    /// such as 0x00C4 for the MX Master's top button. See `logitech`.
    Logitech { cid: u16 },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub trigger: Trigger,
    /// Desktop pixels per mouse count.
    pub speed: f64,
    /// Also send Windows' four-finger up and down gestures (Task View and show desktop). The
    /// window has no switch for it and `load` turns it off: in use it felt unreliable (reported
    /// 2026-12-12, cause not investigated). The engine still supports it.
    pub allow_vertical: bool,
    /// A click of the trigger opens Task View, which shows every desktop. Off, the click goes on
    /// to the app under the cursor.
    pub click_task_view: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            trigger: Trigger::Mouse {
                button: MouseButton::Middle,
            },
            speed: 6.0,
            allow_vertical: false,
            click_task_view: true,
        }
    }
}

impl Settings {
    pub fn path() -> Option<PathBuf> {
        Self::path_for(crate::APP_NAME)
    }

    fn path_for(name: &str) -> Option<PathBuf> {
        let appdata = std::env::var_os("APPDATA")?;
        Some(PathBuf::from(appdata).join(name).join("settings.json"))
    }

    /// The saved settings, under this name or failing that an old one, or the defaults when there
    /// are none or they don't parse.
    pub fn load() -> Settings {
        let read = |name: &str| {
            Self::path_for(name)
                .and_then(|p| std::fs::read_to_string(p).ok())
                .and_then(|text| serde_json::from_str::<Settings>(&text).ok())
        };
        let mut settings = read(crate::APP_NAME)
            .or_else(|| crate::OLD_APP_NAMES.iter().find_map(|name| read(name)))
            .unwrap_or_default();
        settings.speed = clamp_speed(settings.speed);
        settings.allow_vertical = false;
        settings
    }

    pub fn save(&self) -> Result<(), String> {
        let path = Self::path().ok_or("APPDATA isn't set")?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(&path, text).map_err(|e| e.to_string())
    }
}

/// Rounds to the slider's step and keeps it in range.
pub fn clamp_speed(speed: f64) -> f64 {
    if !speed.is_finite() {
        return Settings::default().speed;
    }
    ((speed / SPEED_STEP).round() * SPEED_STEP).clamp(SPEED_MIN, SPEED_MAX)
}
