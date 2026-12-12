//! Times Task View: from Win+Tab, and from the release of a trigger click, to Task View being the
//! foreground window. Task View opens and closes on screen a few times.
//! `cargo run -p swipe-engine --example taskview`

use std::thread::sleep;
use std::time::{Duration, Instant};

use swipe_engine::settings::{MouseButton, Settings, Trigger};
use swipe_engine::{Engine, Status};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBD_EVENT_FLAGS, KEYBDINPUT,
    KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, MOUSE_EVENT_FLAGS, MOUSEEVENTF_MIDDLEDOWN,
    MOUSEEVENTF_MIDDLEUP, MOUSEINPUT, SendInput, VIRTUAL_KEY,
};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowTextW};

fn key(vk: u16, scan: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: scan,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn mouse(flags: MOUSE_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dwFlags: flags,
                ..Default::default()
            },
        },
    }
}

fn send(inputs: &[INPUT]) {
    unsafe { SendInput(inputs, size_of::<INPUT>() as i32) };
}

fn task_view_open() -> bool {
    let mut buf = [0u16; 64];
    let n = unsafe { GetWindowTextW(GetForegroundWindow(), &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize]) == "Task View"
}

/// Milliseconds until Task View is the foreground window, or None after 3s.
fn wait_open(since: Instant) -> Option<f64> {
    while since.elapsed() < Duration::from_secs(3) {
        if task_view_open() {
            return Some(since.elapsed().as_secs_f64() * 1000.0);
        }
        sleep(Duration::from_millis(1));
    }
    None
}

fn close() {
    let ext = KEYBD_EVENT_FLAGS(0);
    send(&[key(0x1B, 0x01, ext), key(0x1B, 0x01, KEYEVENTF_KEYUP)]);
    let t = Instant::now();
    while task_view_open() && t.elapsed() < Duration::from_secs(3) {
        sleep(Duration::from_millis(5));
    }
    sleep(Duration::from_millis(900));
}

fn main() {
    let settings = Settings {
        trigger: Trigger::Mouse {
            button: MouseButton::Middle,
        },
        click_task_view: true,
        ..Settings::default()
    };
    let engine = Engine::start(settings, |_| {});
    engine.keep_patches_on_quit();
    while !matches!(engine.status(), Some(Status::Patched(_)) | Some(Status::Failed(_))) {
        sleep(Duration::from_millis(100));
    }
    sleep(Duration::from_millis(500));

    for i in 0..4 {
        let t = Instant::now();
        send(&[
            key(0x5B, 0x5B, KEYEVENTF_EXTENDEDKEY),
            key(0x09, 0x0F, KEYBD_EVENT_FLAGS(0)),
            key(0x09, 0x0F, KEYEVENTF_KEYUP),
            key(0x5B, 0x5B, KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP),
        ]);
        println!("Win+Tab #{i}: {:?} ms", wait_open(t).map(|ms| ms.round()));
        close();
    }
    for i in 0..4 {
        send(&[mouse(MOUSEEVENTF_MIDDLEDOWN)]);
        sleep(Duration::from_millis(70));
        let t = Instant::now();
        send(&[mouse(MOUSEEVENTF_MIDDLEUP)]);
        let opened = wait_open(t).map(|ms| ms.round());
        // The fingers lift after Task View opens; it must still be open, with nothing tapped.
        sleep(Duration::from_millis(500));
        println!(
            "click #{i}: {opened:?} ms after release; still open 0.5s later: {}",
            task_view_open()
        );
        close();
    }

    // A fling, then a click right away: does Task View wait for the switch animation?
    for (i, step) in [-30, 30].into_iter().enumerate() {
        send(&[mouse(MOUSEEVENTF_MIDDLEDOWN)]);
        sleep(Duration::from_millis(30));
        for _ in 0..40 {
            send(&[mouse_move(step)]);
            sleep(Duration::from_millis(4));
        }
        send(&[mouse(MOUSEEVENTF_MIDDLEUP)]);
        sleep(Duration::from_millis(40));
        send(&[mouse(MOUSEEVENTF_MIDDLEDOWN)]);
        sleep(Duration::from_millis(60));
        let t = Instant::now();
        send(&[mouse(MOUSEEVENTF_MIDDLEUP)]);
        println!(
            "fling then click #{i}: {:?} ms after the click's release",
            wait_open(t).map(|ms| ms.round())
        );
        close();
    }

    // Win+Tab, then Esc while Task View is still opening: how long until it's closed?
    for i in 0..3 {
        send(&[
            key(0x5B, 0x5B, KEYEVENTF_EXTENDEDKEY),
            key(0x09, 0x0F, KEYBD_EVENT_FLAGS(0)),
            key(0x09, 0x0F, KEYEVENTF_KEYUP),
            key(0x5B, 0x5B, KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP),
        ]);
        let _ = wait_open(Instant::now());
        sleep(Duration::from_millis(60));
        let t = Instant::now();
        send(&[key(0x1B, 0x01, KEYBD_EVENT_FLAGS(0)), key(0x1B, 0x01, KEYEVENTF_KEYUP)]);
        while task_view_open() && t.elapsed() < Duration::from_secs(3) {
            sleep(Duration::from_millis(1));
        }
        println!("Esc while opening #{i}: closed after {} ms", t.elapsed().as_millis());
        sleep(Duration::from_millis(900));
    }
}

fn mouse_move(dx: i32) -> INPUT {
    use windows::Win32::UI::Input::KeyboardAndMouse::MOUSEEVENTF_MOVE;
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx,
                dwFlags: MOUSEEVENTF_MOVE,
                ..Default::default()
            },
        },
    }
}
