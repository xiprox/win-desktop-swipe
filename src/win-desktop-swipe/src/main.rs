//! Windows Desktop Swipe: hold a mouse button or key and move the mouse to swipe between virtual
//! desktops, the way four fingers on a touchscreen do. This is the app: the settings window and
//! the tray icon. The engine crate does the swiping.

// A release build has no console window; a debug build keeps one for the engine's messages.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod theme;
mod tray;
mod updates;
mod view;

use std::rc::Rc;
use std::time::Duration;

use gpui_kit::component::Theme;
use gpui_kit::*;
use swipe_engine::autostart;
use swipe_engine::instance::Instance;
use swipe_engine::settings::{Settings, clamp_speed};
use swipe_engine::{APP_NAME, Engine, Event, Status};

use crate::tray::Tray;
use crate::updates::{Install, ReadyToQuit, State as UpdateState, Updates};
use crate::view::SettingsView;

/// How often the app tries again to install a ready update by itself, while the window is open
/// or a swipe is under way.
const QUIET_INSTALL_RETRY: Duration = Duration::from_secs(60);

/// What the tray, a second start of the app, and the engine ask of the app.
pub enum Command {
    Show,
    ToggleAutostart,
    /// The tray's update item: install a ready update, or look for one.
    Update,
    Quit,
    Engine(Event),
}

pub struct Model {
    /// `None` once quitting has stopped it.
    engine: Option<Engine>,
    pub settings: Settings,
    pub status: Option<Status>,
    /// The Bind button is waiting for a button or key.
    pub binding: bool,
    pub autostart: bool,
    pub updates: Entity<Updates>,
    window: Option<AnyWindowHandle>,
    autostart_changed: Option<bool>,
}

impl Model {
    fn apply(&mut self, save: bool) {
        if let Some(engine) = &self.engine {
            engine.set_settings(self.settings.clone());
        }
        if save && let Err(e) = self.settings.save() {
            eprintln!("couldn't save settings: {e}");
        }
    }

    /// Sets Speed while the slider moves; `save` writes it once the slider is let go.
    pub fn set_speed(&mut self, speed: f64, save: bool, cx: &mut Context<Self>) {
        let speed = clamp_speed(speed);
        if speed != self.settings.speed || save {
            self.settings.speed = speed;
            self.apply(save);
            cx.notify();
        }
    }

    pub fn toggle_click_task_view(&mut self, cx: &mut Context<Self>) {
        self.settings.click_task_view = !self.settings.click_task_view;
        self.apply(true);
        cx.notify();
    }

    /// Task Scheduler takes about a second to make or remove the task, so the switch moves at
    /// once, the work runs off the UI thread, and the switch moves back if it fails.
    pub fn toggle_autostart(&mut self, cx: &mut Context<Self>) {
        let on = !self.autostart;
        self.set_autostart_shown(on, cx);
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { autostart::set_enabled(on) })
                .await;
            if let Err(e) = result {
                eprintln!("couldn't change Start with Windows: {e}");
                this.update(cx, |m, cx| m.set_autostart_shown(!on, cx)).ok();
            }
        })
        .detach();
    }

    fn set_autostart_shown(&mut self, on: bool, cx: &mut Context<Self>) {
        self.autostart = on;
        self.autostart_changed = Some(on);
        cx.notify();
    }

    pub fn bind(&mut self, cx: &mut Context<Self>) {
        if let Some(engine) = &self.engine {
            engine.bind();
            self.binding = true;
            cx.notify();
        }
    }

    pub fn cancel_bind(&mut self, cx: &mut Context<Self>) {
        if self.binding {
            if let Some(engine) = &self.engine {
                engine.cancel_bind();
            }
            self.binding = false;
            cx.notify();
        }
    }

    fn on_engine(&mut self, event: Event, cx: &mut Context<Self>) {
        match event {
            Event::Bound(trigger) => {
                self.binding = false;
                self.settings.trigger = trigger;
                if let Err(e) = self.settings.save() {
                    eprintln!("couldn't save settings: {e}");
                }
            }
            Event::BindCanceled => self.binding = false,
            Event::Status(status) => self.status = Some(status),
        }
        cx.notify();
    }
}

fn main() {
    // Velopack starts the program with arguments of its own to run its install, update, and
    // uninstall hooks, and exits after them, so this comes before anything else. A downloaded
    // update installs only when the app asks, never as a program starts: a second start while
    // the app runs would otherwise install over the running copy. (read in velopack 1.2.161,
    // src/app.rs, VelopackApp::run; and plates, src/plates/src/main.rs)
    velopack::VelopackApp::build()
        .set_auto_apply_on_startup(false)
        .on_before_uninstall_fast_callback(|_| {
            let _ = autostart::set_enabled(false);
        })
        .run();

    let background = std::env::args().any(|a| a == autostart::BACKGROUND_ARG);
    let Some(instance) = Instance::acquire() else {
        return;
    };
    let (commands_tx, commands) = async_channel::unbounded::<Command>();
    let show = commands_tx.clone();
    instance.on_show(move || {
        let _ = show.try_send(Command::Show);
    });

    let starts_with_windows = autostart::migrate();
    let settings = Settings::load();
    let events = commands_tx.clone();
    let engine = Engine::start(settings.clone(), move |event| {
        let _ = events.try_send(Command::Engine(event));
    });

    application()
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx: &mut App| {
            gpui_kit::init(cx);
            // gpui-base's Root fills the window with the theme's background; the view paints its
            // own. (read in plates, src/plates/src/app.rs, open_rack)
            cx.global_mut::<Theme>().tokens.background = transparent_black().into();

            let updates = cx.new(Updates::new);
            let model = cx.new(|_| Model {
                engine: Some(engine),
                settings,
                status: None,
                binding: false,
                autostart: starts_with_windows,
                updates: updates.clone(),
                window: None,
                autostart_changed: None,
            });
            let (state, version) = {
                let u = updates.read(cx);
                (u.state.clone(), u.version.clone())
            };
            let tray = Rc::new(
                Tray::new(commands_tx.clone(), model.read(cx).autostart, (&state, &version))
                    .inspect_err(|e| eprintln!("couldn't add the tray icon: {e}"))
                    .ok(),
            );
            // Without a tray icon there'd be no way back to a closed window, so it opens anyway.
            if !background || tray.is_none() {
                show_window(&model, cx);
            }

            // Velopack's updater has started and waits for this process to end.
            let m = model.clone();
            cx.subscribe(&updates, move |_, _: &ReadyToQuit, cx| quit(&m, cx))
                .detach();
            // The tray's update item follows the update's state, and a ready update installs by
            // itself when nobody is looking.
            let (m, t) = (model.clone(), tray.clone());
            cx.observe(&updates, move |updates, cx| {
                if let Some(tray) = t.as_ref() {
                    tray.show_update(&updates.read(cx).state);
                }
                install_quietly(&m, cx);
            })
            .detach();
            // The tray's check item follows the window's switch. A click on the item checks it
            // before the app hears of it, so it's set again from the app's state either way.
            let t = tray.clone();
            cx.observe(&model, move |model, cx| {
                let changed = model.update(cx, |m, _| m.autostart_changed.take());
                if let (Some(on), Some(tray)) = (changed, t.as_ref()) {
                    tray.show_autostart(on);
                }
            })
            .detach();
            let m = model.clone();
            cx.spawn(async move |cx| {
                loop {
                    cx.background_executor().timer(QUIET_INSTALL_RETRY).await;
                    cx.update(|cx| install_quietly(&m, cx));
                }
            })
            .detach();

            cx.spawn(async move |cx| {
                while let Ok(command) = commands.recv().await {
                    let quit_now = matches!(command, Command::Quit);
                    cx.update(|cx| {
                        match command {
                            Command::Show => show_window(&model, cx),
                            Command::ToggleAutostart => {
                                model.update(cx, |m, cx| m.toggle_autostart(cx))
                            }
                            Command::Update => updates.update(cx, |u, cx| {
                                if u.is_ready() {
                                    u.install(Install::Restart, cx)
                                } else {
                                    u.check(cx)
                                }
                            }),
                            // With an update ready, the updater installs it once the app has
                            // quit, and the app quits when it hears the updater has started.
                            Command::Quit if updates.read(cx).is_ready() => {
                                updates.update(cx, |u, cx| u.install(Install::OnQuit, cx))
                            }
                            Command::Quit => quit(&model, cx),
                            Command::Engine(event) => {
                                model.update(cx, |m, cx| m.on_engine(event, cx))
                            }
                        }
                    });
                    if quit_now {
                        break;
                    }
                }
            })
            .detach();
        });
}

/// Stops the engine, which unhooks input and puts Explorer's code back, and quits.
fn quit(model: &Entity<Model>, cx: &mut App) {
    let engine = model.update(cx, |m, _| m.engine.take());
    drop(engine);
    cx.quit();
}

/// Installs a ready update and restarts in the tray, if nobody would notice: the window is closed
/// and no swipe is under way. The restart takes about a second.
fn install_quietly(model: &Entity<Model>, cx: &mut App) {
    let updates = model.read(cx).updates.clone();
    if !updates.read(cx).is_ready() {
        return;
    }
    let window_open = model
        .read(cx)
        .window
        .is_some_and(|w| w.update(cx, |_, _, _| ()).is_ok());
    let swiping = model.read(cx).engine.as_ref().is_some_and(Engine::is_swiping);
    if !window_open && !swiping {
        updates.update(cx, |u, cx| u.install(Install::RestartInBackground, cx));
    }
}

/// What the window's footer and the tray's item say about updates.
pub fn update_label(state: &UpdateState, version: &str) -> String {
    match state {
        UpdateState::NotInstalled | UpdateState::Idle => format!("Version {version}"),
        UpdateState::Checking => "Checking for updates…".into(),
        UpdateState::UpToDate => format!("Version {version} · up to date"),
        UpdateState::Failed => format!("Version {version} · couldn't check"),
        UpdateState::Downloading(v) => format!("Downloading {v}…"),
        UpdateState::Ready(v) => format!("Restart to update to {v}"),
        UpdateState::Installing => "Updating…".into(),
    }
}

/// Brings the window to the front on the virtual desktop showing now, or opens it there.
fn show_window(model: &Entity<Model>, cx: &mut App) {
    if let Some(handle) = model.read(cx).window
        && handle
            .update(cx, |_, window, _| {
                move_to_current_desktop(window);
                window.activate_window();
            })
            .is_ok()
    {
        return;
    }
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::centered(
            size(px(view::WINDOW_W), px(view::WINDOW_H)),
            cx,
        )),
        // The view draws its own title bar, with Windows' drag and caption-button behavior.
        titlebar: Some(TitlebarOptions {
            title: Some(APP_NAME.into()),
            appears_transparent: true,
            traffic_light_position: None,
        }),
        focus: true,
        show: true,
        kind: WindowKind::Normal,
        is_resizable: false,
        is_minimizable: true,
        window_background: WindowBackgroundAppearance::Opaque,
        app_id: Some("WinDesktopSwipe".into()),
        ..Default::default()
    };
    let m = model.clone();
    match gpui_kit::open_window(options, cx, move |window, cx| {
        cx.new(|cx| SettingsView::new(m, window, cx))
    }) {
        Ok((handle, _)) => {
            model.update(cx, |m, _| m.window = Some(handle));
            // The shell learns a new window's desktop once it's shown, after this call returns.
            cx.defer(move |cx| {
                let _ = handle.update(cx, |_, window, _| move_to_current_desktop(window));
            });
        }
        Err(e) => eprintln!("couldn't open the window: {e}"),
    }
}

/// Moves the window to the virtual desktop showing now. A window stays on the desktop it was
/// made on, and Windows makes a newly started program's window on the desktop of the window that
/// started it, which needn't be the one showing; activating it then switches desktops or does
/// nothing. Windows lets a process move only its own windows, which is all this needs.
/// (measured on Windows 11 build 26300, 2026-12-12: started from a terminal on another desktop,
/// the window opened cloaked on that desktop)
fn move_to_current_desktop(window: &Window) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_BINARY, RegGetValueW};
    use windows::Win32::UI::Shell::{IVirtualDesktopManager, VirtualDesktopManager};
    use windows::core::{GUID, w};

    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return;
    };
    let RawWindowHandle::Win32(h) = handle.as_raw() else {
        return;
    };
    let hwnd = HWND(h.hwnd.get() as *mut _);
    unsafe {
        let Ok(manager): windows::core::Result<IVirtualDesktopManager> =
            CoCreateInstance(&VirtualDesktopManager, None, CLSCTX_ALL)
        else {
            return;
        };
        if manager
            .IsWindowOnCurrentVirtualDesktop(hwnd)
            .is_ok_and(|on| on.as_bool())
        {
            return;
        }
        // Windows has no public call for the current desktop's ID; Explorer keeps it in this
        // registry value, in GUID memory order.
        let mut id = [0u8; 16];
        let mut size = id.len() as u32;
        let found = RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\VirtualDesktops"),
            w!("CurrentVirtualDesktop"),
            RRF_RT_REG_BINARY,
            None,
            Some(id.as_mut_ptr() as *mut _),
            Some(&mut size),
        );
        if found.is_err() || size != 16 {
            return;
        }
        let guid = GUID {
            data1: u32::from_le_bytes([id[0], id[1], id[2], id[3]]),
            data2: u16::from_le_bytes([id[4], id[5]]),
            data3: u16::from_le_bytes([id[6], id[7]]),
            data4: id[8..16].try_into().unwrap(),
        };
        let _ = manager.MoveWindowToDesktop(hwnd, &guid);
    }
}
