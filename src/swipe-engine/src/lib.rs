//! Windows Desktop Swipe's engine: hold a mouse button or key, move the mouse, and Windows 11's own
//! four-finger touchscreen swipe follows, driven by a fake touchscreen. The patcher tunes that
//! swipe inside Explorer for a mouse.

/// The app's name as people see it: the window title, the tray, the Start with Windows entry,
/// and the settings folders under `%APPDATA%` and `%LOCALAPPDATA%`.
pub const APP_NAME: &str = "Windows Desktop Swipe";
/// Names the app had before. Their settings folders, symbol caches, and Start with Windows
/// entries are carried over when the current name has none.
pub const OLD_APP_NAMES: [&str; 2] = ["Windows Swipe Fix", "Desktop Swipe"];

#[cfg(windows)]
pub mod autostart;
#[cfg(windows)]
mod engine;
#[cfg(windows)]
mod injector;
#[cfg(windows)]
mod input;
#[cfg(windows)]
pub mod instance;
pub mod logitech;
pub mod patcher;
#[cfg(windows)]
pub mod selftest;
pub mod settings;
#[cfg(windows)]
mod win;

#[cfg(windows)]
pub use engine::{Engine, Event, Status};
#[cfg(windows)]
pub use input::trigger_name;
