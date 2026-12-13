//! The input thread: low-level hooks catch the trigger and freeze the cursor while it's held, raw
//! input measures the mouse's movement, and the fingers follow.
//!
//! Hook procedures and window procedures have no context argument, so the thread's state lives in
//! a thread-local. Every callback runs on this thread, from inside `GetMessageW`.

use std::cell::RefCell;
use std::sync::Arc;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBD_EVENT_FLAGS, KEYBDINPUT,
    KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, MOUSE_EVENT_FLAGS, MOUSEEVENTF_MIDDLEDOWN,
    MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_XDOWN,
    MOUSEEVENTF_XUP, MOUSEINPUT, SendInput, VIRTUAL_KEY, VK_ESCAPE,
};
use windows::Win32::UI::Input::{
    GetRawInputData, HRAWINPUT, RAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER, RID_INPUT,
    RIDEV_INPUTSINK, RIM_TYPEMOUSE, RegisterRawInputDevices,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

use crate::engine::Shared;
use crate::injector::Injector;
use crate::settings::{MouseButton, Settings, Trigger};
use crate::Event;

/// `dwExtraInfo` on the clicks and key taps this app sends on to other apps, so its own hooks let
/// them through.
const TAG: usize = 0x5357_4950;
/// Windows' recognizer ignores a swipe's first ~17px and then subtracts them, so the fingers are
/// pushed this far as they go down: the swipe has no dead zone, and Explorer's ~0.1s of setup
/// starts before the mouse moves. (measured with touch-inject-test --slop, 2026-12-12)
const WINDOWS_SLOP: i32 = 17;
/// A release this soon after the press, with at most this much movement in mouse counts, is a
/// click and goes on to the app under the cursor.
const CLICK_TIME: Duration = Duration::from_millis(250);
const CLICK_WOBBLE: f64 = 4.0;
/// The fingers stay this far from the monitor's edges, in pixels.
pub(crate) const MARGIN_X: i32 = 250;
const MARGIN_Y: i32 = 150;
/// When this many hook moves arrive with no raw input (remote desktop, some tablets), the hook's
/// movement drives the fingers.
const RAW_FALLBACK_MOVES: u32 = 3;

pub(crate) const WM_APP_SETTINGS: u32 = WM_APP + 1;
/// wParam 1 starts listening for a new trigger, 0 stops.
pub(crate) const WM_APP_BIND: u32 = WM_APP + 2;
const WM_APP_TAP: u32 = WM_APP + 3;
/// A Logitech button that Options+ diverts: wParam is its CID, lParam 1 for down and 0 for up.
pub(crate) const WM_APP_LOGITECH: u32 = WM_APP + 4;
const WM_APP_TASK_VIEW: u32 = WM_APP + 5;

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

struct State {
    shared: Arc<Shared>,
    injector: Injector,
    key_hook: Option<HHOOK>,
    settings: Settings,
    binding: bool,
    swallow_mouse_up: Option<(u32, u16)>,
    swallow_key_up: Option<u32>,

    armed: bool,
    gesture: bool,
    frozen: POINT,
    monitor: RECT,
    raw: (f64, f64),
    hook: (f64, f64),
    raw_events: u32,
    hook_moves: u32,
    anchor: (i32, i32),
    slop: (i32, i32),
    pressed: Instant,
    max_movement: f64,
    finger_gain: f64,
}

/// Runs the input thread's message loop until `WM_QUIT`.
pub(crate) fn run(shared: Arc<Shared>) {
    crate::win::raise_thread_priority();
    let settings = shared.settings.lock().unwrap().clone();
    STATE.with(|s| {
        *s.borrow_mut() = Some(State {
            shared: shared.clone(),
            injector: Injector::start(),
            key_hook: None,
            settings,
            binding: false,
            swallow_mouse_up: None,
            swallow_key_up: None,
            armed: false,
            gesture: false,
            frozen: POINT::default(),
            monitor: RECT::default(),
            raw: (0.0, 0.0),
            hook: (0.0, 0.0),
            raw_events: 0,
            hook_moves: 0,
            anchor: (0, 0),
            slop: (0, 0),
            pressed: Instant::now(),
            max_movement: 0.0,
            finger_gain: 1.0,
        })
    });

    unsafe {
        let instance = GetModuleHandleW(None).ok();
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(raw_input_proc),
            hInstance: instance.map(Into::into).unwrap_or_default(),
            lpszClassName: w!("WinDesktopSwipeRawInput"),
            ..Default::default()
        };
        RegisterClassExW(&class);
        let window = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("WinDesktopSwipeRawInput"),
            w!(""),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            instance.map(Into::into),
            None,
        );
        if let Ok(hwnd) = window {
            let mouse = RAWINPUTDEVICE {
                usUsagePage: 1,
                usUsage: 2,
                dwFlags: RIDEV_INPUTSINK,
                hwndTarget: hwnd,
            };
            if let Err(e) = RegisterRawInputDevices(&[mouse], size_of::<RAWINPUTDEVICE>() as u32) {
                eprintln!("raw mouse input unavailable, using the hook's movement: {e}");
            }
        }
        let mouse_hook = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_proc), instance.map(Into::into), 0);
        if let Err(e) = &mouse_hook {
            eprintln!("mouse hook failed: {e}");
        }
        update_key_hook();

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if msg.hwnd.is_invalid() {
                on_thread_message(msg.message, msg.wParam, msg.lParam);
            } else {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }

        if let Ok(h) = mouse_hook {
            let _ = UnhookWindowsHookEx(h);
        }
        with_state(|s| {
            if let Some(h) = s.key_hook.take() {
                let _ = UnhookWindowsHookEx(h);
            }
            if s.armed {
                s.injector.end();
            }
        });
    }
    // Dropping the state stops the injector thread, which lifts any fingers still down.
    STATE.with(|s| s.borrow_mut().take());
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|s| s.try_borrow_mut().ok()?.as_mut().map(f))
}

fn on_thread_message(message: u32, wparam: WPARAM, lparam: LPARAM) {
    match message {
        WM_APP_SETTINGS => {
            with_state(|s| s.settings = s.shared.settings.lock().unwrap().clone());
            update_key_hook();
        }
        WM_APP_BIND => {
            with_state(|s| s.binding = wparam.0 != 0);
            update_key_hook();
        }
        WM_APP_TAP => {
            if let Some((trigger, task_view)) =
                with_state(|s| (s.settings.trigger, s.settings.click_task_view))
            {
                click(trigger, task_view);
            }
        }
        WM_APP_TASK_VIEW => open_task_view(),
        WM_APP_LOGITECH => {
            with_state(|s| s.on_logitech(wparam.0 as u16, lparam.0 != 0));
        }
        _ => {}
    }
}

/// The keyboard hook is in only while a key is the trigger or the window is waiting for a new
/// trigger, so typing never passes through this app otherwise.
fn update_key_hook() {
    with_state(|s| {
        let want = s.binding || matches!(s.settings.trigger, Trigger::Key { .. });
        unsafe {
            match (want, s.key_hook) {
                (true, None) => {
                    let instance = GetModuleHandleW(None).ok().map(Into::into);
                    s.key_hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(key_proc), instance, 0)
                        .inspect_err(|e| eprintln!("keyboard hook failed: {e}"))
                        .ok();
                }
                (false, Some(h)) => {
                    let _ = UnhookWindowsHookEx(h);
                    s.key_hook = None;
                }
                _ => {}
            }
        }
    });
}

unsafe extern "system" fn mouse_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        let info = unsafe { &*(lparam.0 as *const MSLLHOOKSTRUCT) };
        if info.dwExtraInfo != TAG
            && with_state(|s| s.on_mouse(wparam.0 as u32, info)).unwrap_or(false)
        {
            return LRESULT(1);
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

unsafe extern "system" fn key_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        let info = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        if info.dwExtraInfo != TAG
            && with_state(|s| s.on_key(wparam.0 as u32, info)).unwrap_or(false)
        {
            return LRESULT(1);
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

unsafe extern "system" fn raw_input_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_INPUT {
        with_state(|s| {
            if s.armed {
                s.on_raw_input(HRAWINPUT(lparam.0 as *mut _));
            }
        });
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// The button a mouse message is about, with the up message that ends it.
fn mouse_button(msg: u32, data: u32) -> Option<(MouseButton, bool)> {
    let x = (data >> 16) as u16;
    Some(match msg {
        WM_MBUTTONDOWN => (MouseButton::Middle, true),
        WM_MBUTTONUP => (MouseButton::Middle, false),
        WM_RBUTTONDOWN => (MouseButton::Right, true),
        WM_RBUTTONUP => (MouseButton::Right, false),
        WM_XBUTTONDOWN if x == XBUTTON1 => (MouseButton::Back, true),
        WM_XBUTTONUP if x == XBUTTON1 => (MouseButton::Back, false),
        WM_XBUTTONDOWN if x == XBUTTON2 => (MouseButton::Forward, true),
        WM_XBUTTONUP if x == XBUTTON2 => (MouseButton::Forward, false),
        _ => return None,
    })
}

impl State {
    /// Returns true to swallow the message.
    fn on_mouse(&mut self, msg: u32, info: &MSLLHOOKSTRUCT) -> bool {
        if msg == WM_MOUSEMOVE {
            if !self.armed {
                return false;
            }
            self.hook.0 += (info.pt.x - self.frozen.x) as f64;
            self.hook.1 += (info.pt.y - self.frozen.y) as f64;
            self.hook_moves += 1;
            if self.raw_events == 0 && self.hook_moves >= RAW_FALLBACK_MOVES {
                self.on_movement();
            }
            // Swallowing the move keeps the cursor where it was.
            return true;
        }
        let Some((button, down)) = mouse_button(msg, info.mouseData) else {
            return false;
        };
        let x = (info.mouseData >> 16) as u16;
        if self.swallow_mouse_up == Some((msg, x)) {
            self.swallow_mouse_up = None;
            return true;
        }
        if self.binding && down {
            let up = match button {
                MouseButton::Middle => WM_MBUTTONUP,
                MouseButton::Right => WM_RBUTTONUP,
                MouseButton::Back | MouseButton::Forward => WM_XBUTTONUP,
            };
            self.swallow_mouse_up = Some((up, x));
            self.bound(Trigger::Mouse { button });
            return true;
        }
        if self.settings.trigger != (Trigger::Mouse { button }) {
            return false;
        }
        if down && !self.armed {
            self.arm();
            return true;
        }
        if !down && self.armed {
            self.release();
            return true;
        }
        false
    }

    fn on_key(&mut self, msg: u32, info: &KBDLLHOOKSTRUCT) -> bool {
        let down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
        let up = msg == WM_KEYUP || msg == WM_SYSKEYUP;
        if up && self.swallow_key_up == Some(info.vkCode) {
            self.swallow_key_up = None;
            return true;
        }
        if self.binding && down {
            self.swallow_key_up = Some(info.vkCode);
            if info.vkCode == VK_ESCAPE.0 as u32 {
                self.binding = false;
                (self.shared.events)(Event::BindCanceled);
                update_key_hook_later();
            } else {
                self.bound(Trigger::Key {
                    vk: info.vkCode,
                    scan: info.scanCode,
                    extended: (info.flags & LLKHF_EXTENDED).0 != 0,
                });
            }
            return true;
        }
        let Trigger::Key { vk, .. } = self.settings.trigger else {
            return false;
        };
        if info.vkCode != vk {
            return false;
        }
        if down {
            // Auto-repeat sends more key downs while the key is held; they're swallowed too.
            if !self.armed {
                self.arm();
            }
            return true;
        }
        if up && self.armed {
            self.release();
            return true;
        }
        false
    }

    /// A diverted Logitech button, from the Logitech listener's thread by way of a message.
    fn on_logitech(&mut self, cid: u16, down: bool) {
        let trigger = Trigger::Logitech { cid };
        if self.binding {
            if down {
                self.bound(trigger);
            }
            return;
        }
        if self.settings.trigger != trigger {
            return;
        }
        if down && !self.armed {
            self.arm();
        } else if !down && self.armed {
            self.release();
        }
    }

    fn bound(&mut self, trigger: Trigger) {
        self.binding = false;
        self.settings.trigger = trigger;
        self.shared.settings.lock().unwrap().trigger = trigger;
        (self.shared.events)(Event::Bound(trigger));
        update_key_hook_later();
    }

    fn on_raw_input(&mut self, handle: HRAWINPUT) {
        let mut raw = RAWINPUT::default();
        let mut size = size_of::<RAWINPUT>() as u32;
        let read = unsafe {
            GetRawInputData(
                handle,
                RID_INPUT,
                Some(&mut raw as *mut _ as *mut _),
                &mut size,
                size_of::<RAWINPUTHEADER>() as u32,
            )
        };
        if read == 0 || read == u32::MAX || raw.header.dwType != RIM_TYPEMOUSE.0 {
            return;
        }
        let mouse = unsafe { raw.data.mouse };
        // Absolute positions (remote desktop, tablets) are left to the hook fallback.
        if mouse.usFlags.0 & 1 != 0 {
            return;
        }
        if mouse.lLastX == 0 && mouse.lLastY == 0 {
            return; // a button-only event
        }
        self.raw.0 += mouse.lLastX as f64;
        self.raw.1 += mouse.lLastY as f64;
        self.raw_events += 1;
        self.on_movement();
    }

    fn arm(&mut self) {
        self.armed = true;
        self.shared
            .armed
            .store(true, std::sync::atomic::Ordering::Relaxed);
        self.gesture = false;
        unsafe {
            let _ = GetCursorPos(&mut self.frozen);
            let monitor = MonitorFromPoint(self.frozen, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            let _ = GetMonitorInfoW(monitor, &mut info);
            self.monitor = info.rcMonitor;
        }
        self.raw = (0.0, 0.0);
        self.hook = (0.0, 0.0);
        self.raw_events = 0;
        self.hook_moves = 0;
        self.max_movement = 0.0;
        self.pressed = Instant::now();
        self.finger_gain = self.shared.finger_gain();
        // Fingers down at once. With up/down allowed, the first movement decides the axis, so the
        // fingers wait for it.
        if !self.settings.allow_vertical {
            self.start_gesture(1, 0);
            self.update_fingers();
        }
    }

    fn start_gesture(&mut self, dir_x: i32, dir_y: i32) {
        self.gesture = true;
        let m = self.monitor;
        self.anchor = ((m.left + m.right) / 2, (m.top + m.bottom) / 2);
        // Which way the push goes doesn't matter: Explorer measures from where it recognized the
        // swipe.
        self.slop = (dir_x * WINDOWS_SLOP, dir_y * WINDOWS_SLOP);
        self.injector.begin(self.anchor.0, self.anchor.1);
    }

    fn release(&mut self) {
        self.armed = false;
        self.shared
            .armed
            .store(false, std::sync::atomic::Ordering::Relaxed);
        let acts = self.shared.passes_clicks();
        if !self.gesture {
            if acts {
                post_message(WM_APP_TAP);
            }
            return;
        }
        self.gesture = false;
        let is_click = self.pressed.elapsed() < CLICK_TIME && self.max_movement <= CLICK_WOBBLE;
        if is_click && acts && self.settings.click_task_view {
            // Task View opens at once, and the fingers lift once they've been still long enough
            // not to read as a flick. Waiting for the lift first added ~100ms (measured with
            // examples/taskview.rs, 2026-12-12).
            post_message(WM_APP_TASK_VIEW);
            self.injector.end_quietly(None);
        } else if is_click {
            let trigger = self.settings.trigger;
            self.injector
                .end_quietly(acts.then(|| Box::new(move || send_tap(trigger)) as Box<_>));
        } else {
            self.injector.end();
        }
    }

    fn on_movement(&mut self) {
        let (x, y) = self.movement();
        if !self.gesture {
            if x == 0.0 && y == 0.0 {
                return;
            }
            if x.abs() >= y.abs() {
                self.start_gesture(x.signum() as i32, 0);
            } else {
                self.start_gesture(0, y.signum() as i32);
            }
        }
        self.update_fingers();
    }

    fn movement(&self) -> (f64, f64) {
        if self.raw_events > 0 { self.raw } else { self.hook }
    }

    fn update_fingers(&mut self) {
        let (ax, ay) = self.movement();
        self.max_movement = self.max_movement.max(ax.abs()).max(ay.abs());
        let m = self.monitor;
        let gain = self.finger_gain;
        let x = self.anchor.0 + self.slop.0 + (ax * gain).round() as i32;
        let y = if self.settings.allow_vertical {
            self.anchor.1 + self.slop.1 + (ay * gain).round() as i32
        } else {
            self.anchor.1
        };
        let x = x.clamp(m.left + MARGIN_X, (m.right - MARGIN_X).max(m.left + MARGIN_X));
        let y = y.clamp(m.top + MARGIN_Y, (m.bottom - MARGIN_Y).max(m.top + MARGIN_Y));
        self.injector.move_to(x, y);
    }
}

/// A hook can't change hooks while it runs, so the change waits for the next message.
fn update_key_hook_later() {
    unsafe {
        let _ = PostThreadMessageW(
            windows::Win32::System::Threading::GetCurrentThreadId(),
            WM_APP_SETTINGS,
            WPARAM(0),
            LPARAM(0),
        );
    }
}

/// Sends this thread a message, so what it asks for runs after the hook returns, and the hook
/// isn't inside SendInput.
fn post_message(message: u32) {
    unsafe {
        let _ = PostThreadMessageW(
            windows::Win32::System::Threading::GetCurrentThreadId(),
            message,
            WPARAM(0),
            LPARAM(0),
        );
    }
}

/// What a click of the trigger does: open Task View, or send the click on to the app under the
/// cursor.
fn click(trigger: Trigger, task_view: bool) {
    if task_view {
        open_task_view();
    } else {
        send_tap(trigger);
    }
}

/// Presses Win+Tab, Windows' shortcut for Task View, which shows every desktop. The Windows key
/// is an extended key; the tag keeps this app's own keyboard hook out of it.
fn open_task_view() {
    use windows::Win32::UI::Input::KeyboardAndMouse::{VK_LWIN, VK_TAB};
    let (win, tab) = (VK_LWIN.0 as u32, VK_TAB.0 as u32);
    let inputs = [
        key_input(win, 0x5B, KEYEVENTF_EXTENDEDKEY, TAG),
        key_input(tab, 0x0F, KEYBD_EVENT_FLAGS(0), TAG),
        key_input(tab, 0x0F, KEYEVENTF_KEYUP, TAG),
        key_input(win, 0x5B, KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP, TAG),
    ];
    unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) };
}

/// Presses and releases the trigger for the app under the cursor, tagged so this app's hooks
/// let it through.
pub(crate) fn send_tap(trigger: Trigger) {
    let inputs: Vec<INPUT> = match trigger {
        Trigger::Mouse { button } => {
            let (down, up, data) = match button {
                MouseButton::Middle => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, 0),
                MouseButton::Right => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, 0),
                MouseButton::Back => (MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, XBUTTON1 as u32),
                MouseButton::Forward => (MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, XBUTTON2 as u32),
            };
            vec![mouse_input(down, data, TAG), mouse_input(up, data, TAG)]
        }
        Trigger::Key { vk, scan, extended } => {
            let ext = if extended { KEYEVENTF_EXTENDEDKEY } else { KEYBD_EVENT_FLAGS(0) };
            vec![
                key_input(vk, scan, ext, TAG),
                key_input(vk, scan, ext | KEYEVENTF_KEYUP, TAG),
            ]
        }
        // Options+ already gives a diverted button its own action, so a click sends nothing on.
        Trigger::Logitech { .. } => return,
    };
    unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) };
}

pub(crate) fn mouse_input(flags: MOUSE_EVENT_FLAGS, data: u32, tag: usize) -> INPUT {
    mouse_move_input(flags, 0, 0, data, tag)
}

pub(crate) fn mouse_move_input(
    flags: MOUSE_EVENT_FLAGS,
    dx: i32,
    dy: i32,
    data: u32,
    tag: usize,
) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx,
                dy,
                mouseData: data,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: tag,
            },
        },
    }
}

fn key_input(vk: u32, scan: u32, flags: KEYBD_EVENT_FLAGS, tag: usize) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk as u16),
                wScan: scan as u16,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: tag,
            },
        },
    }
}

/// A trigger's name for the window, such as "Middle button" or "Caps Lock".
pub fn trigger_name(trigger: &Trigger) -> String {
    match trigger {
        Trigger::Mouse { button } => match button {
            MouseButton::Middle => "Middle button",
            MouseButton::Right => "Right button",
            MouseButton::Back => "Back button",
            MouseButton::Forward => "Forward button",
        }
        .to_string(),
        Trigger::Key { vk, scan, extended } => {
            let lparam = ((*scan as i32) << 16) | if *extended { 1 << 24 } else { 0 };
            let mut buf = [0u16; 64];
            let len = unsafe {
                windows::Win32::UI::Input::KeyboardAndMouse::GetKeyNameTextW(lparam, &mut buf)
            };
            if len > 0 {
                String::from_utf16_lossy(&buf[..len as usize])
            } else {
                format!("Key {vk}")
            }
        }
        Trigger::Logitech { cid } => crate::logitech::button_name(*cid),
    }
}
