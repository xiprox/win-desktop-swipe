//! The notification-area icon: a click opens the window, and its menu opens the window, turns
//! starting with Windows on or off, and quits.

use std::io::Cursor;

use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::Command;
use crate::updates::State as UpdateState;

pub struct Tray {
    _icon: TrayIcon,
    autostart: CheckMenuItem,
    update: MenuItem,
    version: String,
}

impl Tray {
    /// Call it on GPUI's main thread once the app runs: the tray takes its clicks from that
    /// thread's message loop.
    pub fn new(
        commands: async_channel::Sender<Command>,
        autostart: bool,
        updates: (&UpdateState, &str),
    ) -> Result<Tray, String> {
        let open = MenuItem::new(format!("Open {}", swipe_engine::APP_NAME), true, None);
        let start = CheckMenuItem::new("Start with Windows", true, autostart, None);
        let update = MenuItem::new("", true, None);
        let quit = MenuItem::new("Quit", true, None);
        let menu = Menu::with_items(&[
            &open,
            &start,
            &PredefinedMenuItem::separator(),
            &update,
            &quit,
        ])
        .map_err(|e| e.to_string())?;

        let ids = (
            open.id().clone(),
            start.id().clone(),
            update.id().clone(),
            quit.id().clone(),
        );
        let menu_commands = commands.clone();
        MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
            let command = if event.id == ids.0 {
                Command::Show
            } else if event.id == ids.1 {
                Command::ToggleAutostart
            } else if event.id == ids.2 {
                Command::Update
            } else if event.id == ids.3 {
                Command::Quit
            } else {
                return;
            };
            let _ = menu_commands.try_send(command);
        }));
        TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                let _ = commands.try_send(Command::Show);
            }
        }));

        let icon = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .with_tooltip(swipe_engine::APP_NAME)
            .with_icon(icon(include_bytes!("../icons/tray.png"))?)
            .build()
            .map_err(|e| e.to_string())?;
        let tray = Tray {
            _icon: icon,
            autostart: start,
            update,
            version: updates.1.to_string(),
        };
        tray.show_update(updates.0);
        Ok(tray)
    }

    pub fn show_autostart(&self, on: bool) {
        self.autostart.set_checked(on);
    }

    /// The update item says where an update stands; it can be clicked to look for one, or to
    /// install one that's ready.
    pub fn show_update(&self, state: &UpdateState) {
        let text = match state {
            UpdateState::Idle | UpdateState::UpToDate | UpdateState::Failed => {
                "Check for updates".to_string()
            }
            other => crate::update_label(other, &self.version),
        };
        self.update.set_text(text);
        self.update.set_enabled(matches!(
            state,
            UpdateState::Idle
                | UpdateState::UpToDate
                | UpdateState::Failed
                | UpdateState::Ready(_)
        ));
    }
}

fn icon(png: &[u8]) -> Result<Icon, String> {
    let mut reader = png::Decoder::new(Cursor::new(png))
        .read_info()
        .map_err(|e| e.to_string())?;
    let size = reader
        .output_buffer_size()
        .ok_or("the tray icon is too large to decode")?;
    let mut rgba = vec![0; size];
    let info = reader.next_frame(&mut rgba).map_err(|e| e.to_string())?;
    rgba.truncate(info.buffer_size());
    Icon::from_rgba(rgba, info.width, info.height).map_err(|e| e.to_string())
}
