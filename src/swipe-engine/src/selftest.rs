//! A self-test with fake mouse input: clicks that must not switch desktops, then flings that
//! must. It reads the current desktop from Explorer's registry values, and needs two desktops.

use std::thread::sleep;
use std::time::{Duration, Instant};

use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, MOUSEEVENTF_MIDDLEDOWN,
    MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP,
    MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, SendInput,
};
use windows::Win32::UI::WindowsAndMessaging::{XBUTTON1, XBUTTON2};

use crate::input::{mouse_input, mouse_move_input};
use crate::settings::{MouseButton, Trigger};
use crate::win::desktop_index;
use crate::{Engine, Status};

/// Runs the test and returns whether every step did what it should. `log` hears each step.
pub fn run(engine: &Engine, log: &dyn Fn(&str)) -> bool {
    let start = Instant::now();
    while !matches!(engine.status(), Some(Status::Patched(_)) | Some(Status::Failed(_))) {
        if start.elapsed() > Duration::from_secs(120) {
            log("Explorer's patches didn't settle within 2 minutes");
            break;
        }
        sleep(Duration::from_millis(100));
    }
    log(&format!("Status: {:?}", engine.status()));
    let Some((first, count)) = desktop_index() else {
        log("Couldn't read the current desktop");
        return false;
    };
    if count < 2 {
        log("The test needs at least two desktops");
        return false;
    }
    let trigger = engine.settings().trigger;
    if matches!(trigger, Trigger::Logitech { .. }) {
        log("The trigger is a Logitech button, which the test can't press; bind a mouse button or key to test");
        return false;
    }
    engine.set_pass_clicks(false);
    let mut ok = true;
    let mut check = |what: &str, want_same: bool, before: usize| {
        let now = desktop_index().map(|d| d.0).unwrap_or(usize::MAX);
        let good = (now == before) == want_same;
        ok &= good;
        log(&format!(
            "{what}: desktop {} -> {} ({})",
            before + 1,
            now + 1,
            if good { "good" } else { "WRONG" }
        ));
        now
    };

    press(trigger, true);
    sleep(Duration::from_millis(40));
    press(trigger, false);
    sleep(Duration::from_millis(1000));
    check("Plain click", true, first);

    press(trigger, true);
    sleep(Duration::from_millis(300));
    press(trigger, false);
    sleep(Duration::from_millis(1000));
    check("Still 300ms press", true, first);

    press(trigger, true);
    sleep(Duration::from_millis(20));
    send(&[mouse_move_input(MOUSEEVENTF_MOVE, 2, 0, 0, 0)]);
    sleep(Duration::from_millis(30));
    press(trigger, false);
    sleep(Duration::from_millis(1200));
    check("Wobbly click", true, first);

    // Moving the mouse left drags the desktops left, which brings in the desktop to the right.
    let dir = if first == count - 1 { 1 } else { -1 };
    drag(trigger, dir * 30, 40);
    sleep(Duration::from_millis(1500));
    let after = check("Fling", false, first);
    drag(trigger, -dir * 30, 40);
    sleep(Duration::from_millis(1500));
    check("Fling back", false, after);

    engine.set_pass_clicks(true);
    ok
}

fn send(inputs: &[INPUT]) {
    unsafe { SendInput(inputs, size_of::<INPUT>() as i32) };
}

fn press(trigger: Trigger, down: bool) {
    match trigger {
        Trigger::Mouse { button } => {
            let (flags, data) = match (button, down) {
                (MouseButton::Middle, true) => (MOUSEEVENTF_MIDDLEDOWN, 0),
                (MouseButton::Middle, false) => (MOUSEEVENTF_MIDDLEUP, 0),
                (MouseButton::Right, true) => (MOUSEEVENTF_RIGHTDOWN, 0),
                (MouseButton::Right, false) => (MOUSEEVENTF_RIGHTUP, 0),
                (MouseButton::Back, d) => (if d { MOUSEEVENTF_XDOWN } else { MOUSEEVENTF_XUP }, XBUTTON1 as u32),
                (MouseButton::Forward, d) => (if d { MOUSEEVENTF_XDOWN } else { MOUSEEVENTF_XUP }, XBUTTON2 as u32),
            };
            send(&[mouse_input(flags, data, 0)]);
        }
        Trigger::Key { vk, scan, extended } => {
            use windows::Win32::UI::Input::KeyboardAndMouse::{INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, VIRTUAL_KEY};
            let mut flags = if extended { KEYEVENTF_EXTENDEDKEY } else { KEYBD_EVENT_FLAGS(0) };
            if !down {
                flags |= KEYEVENTF_KEYUP;
            }
            send(&[INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VIRTUAL_KEY(vk as u16),
                        wScan: scan as u16,
                        dwFlags: flags,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            }]);
        }
        Trigger::Logitech { .. } => {}
    }
}

fn drag(trigger: Trigger, step: i32, steps: u32) {
    press(trigger, true);
    sleep(Duration::from_millis(30));
    for _ in 0..steps {
        send(&[mouse_move_input(MOUSEEVENTF_MOVE, step, 0, 0, 0)]);
        sleep(Duration::from_millis(4));
    }
    sleep(Duration::from_millis(10));
    press(trigger, false);
}
