//! The engine's threads and the handle the app holds: the input thread (hooks, raw input, and the
//! touch injector it drives) and the patch thread (keeps Explorer patched and sets the gains).

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, PostThreadMessageW, SM_CXSCREEN, WM_QUIT,
};

use crate::input::{self, MARGIN_X};
use crate::patcher::{Features, Patcher};
use crate::settings::{Settings, Trigger};

/// What the engine tells the app.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// The window's Bind button was waiting, and this button or key was pressed. The engine uses
    /// it already; the app saves it.
    Bound(Trigger),
    /// Esc was pressed while the Bind button was waiting.
    BindCanceled,
    Status(Status),
}

/// Where Explorer's patches stand.
#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    /// A slow step is under way, such as the first symbol download.
    Working(String),
    Patched(Features),
    /// Nothing could be patched; swipes still work, at Windows' own size and speed.
    Failed(String),
}

pub(crate) struct Shared {
    pub settings: Mutex<Settings>,
    finger_gain: AtomicU64,
    pass_clicks: AtomicBool,
    /// The trigger is held: a swipe or a click is under way.
    pub armed: AtomicBool,
    pub events: Box<dyn Fn(Event) + Send + Sync>,
}

impl Shared {
    /// Finger pixels per mouse count.
    pub fn finger_gain(&self) -> f64 {
        f64::from_bits(self.finger_gain.load(Ordering::Relaxed))
    }

    pub fn passes_clicks(&self) -> bool {
        self.pass_clicks.load(Ordering::Relaxed)
    }
}

#[derive(Default)]
struct PatchControl {
    poke: bool,
    quit: bool,
    keep_on_quit: bool,
    status: Option<Status>,
}

pub struct Engine {
    shared: Arc<Shared>,
    input_thread: u32,
    input: Option<JoinHandle<()>>,
    patch: Arc<(Mutex<PatchControl>, Condvar)>,
    patch_thread: Option<JoinHandle<()>>,
}

impl Engine {
    /// Starts the threads. `on_event` runs on the engine's threads, so it must hand events on
    /// quickly, such as into a channel.
    pub fn start(settings: Settings, on_event: impl Fn(Event) + Send + Sync + 'static) -> Engine {
        crate::win::opt_out_of_throttling();
        let shared = Arc::new(Shared {
            settings: Mutex::new(settings.clone()),
            finger_gain: AtomicU64::new(settings.speed.to_bits()),
            pass_clicks: AtomicBool::new(true),
            armed: AtomicBool::new(false),
            events: Box::new(on_event),
        });

        let (tid_tx, tid_rx) = std::sync::mpsc::channel();
        let s = shared.clone();
        let input = std::thread::Builder::new()
            .name("input".into())
            .spawn(move || {
                let _ = tid_tx.send(unsafe { GetCurrentThreadId() });
                input::run(s);
            })
            .expect("the input thread should start");
        let input_thread = tid_rx.recv().expect("the input thread should report its id");
        // Diverted Logitech buttons arrive on the listener's threads and go to the input thread,
        // which owns the gesture state.
        crate::logitech::start(move |cid, down| unsafe {
            let _ = PostThreadMessageW(
                input_thread,
                input::WM_APP_LOGITECH,
                WPARAM(cid as usize),
                LPARAM(down as isize),
            );
        });

        let patch = Arc::new((Mutex::new(PatchControl::default()), Condvar::new()));
        let (s, p) = (shared.clone(), patch.clone());
        let patch_thread = std::thread::Builder::new()
            .name("patcher".into())
            .spawn(move || run_patcher(&s, &p))
            .expect("the patch thread should start");

        Engine {
            shared,
            input_thread,
            input: Some(input),
            patch,
            patch_thread: Some(patch_thread),
        }
    }

    pub fn settings(&self) -> Settings {
        self.shared.settings.lock().unwrap().clone()
    }

    pub fn set_settings(&self, settings: Settings) {
        *self.shared.settings.lock().unwrap() = settings;
        self.post(input::WM_APP_SETTINGS, 0);
        let (lock, wake) = &*self.patch;
        lock.lock().unwrap().poke = true;
        wake.notify_one();
    }

    /// The next press of a mouse button other than the left, or of a key, becomes the trigger.
    /// Esc cancels.
    pub fn bind(&self) {
        self.post(input::WM_APP_BIND, 1);
    }

    pub fn cancel_bind(&self) {
        self.post(input::WM_APP_BIND, 0);
    }

    /// The last status the patch thread reported, if any yet.
    pub fn status(&self) -> Option<Status> {
        self.patch.0.lock().unwrap().status.clone()
    }

    /// Whether a click of the trigger does anything (opens Task View, or goes on to the app under
    /// the cursor). The self-test turns it off so its clicks do nothing.
    pub fn set_pass_clicks(&self, on: bool) {
        self.shared.pass_clicks.store(on, Ordering::Relaxed);
    }

    /// Whether the trigger is held right now, so a restart would cut a swipe short.
    pub fn is_swiping(&self) -> bool {
        self.shared.armed.load(Ordering::Relaxed)
    }

    /// Leaves Explorer patched when the engine stops, instead of putting its code back.
    pub fn keep_patches_on_quit(&self) {
        self.patch.0.lock().unwrap().keep_on_quit = true;
    }

    fn post(&self, msg: u32, wparam: usize) {
        unsafe {
            let _ = PostThreadMessageW(self.input_thread, msg, WPARAM(wparam), LPARAM(0));
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.post(WM_QUIT, 0);
        if let Some(t) = self.input.take() {
            let _ = t.join();
        }
        {
            let (lock, wake) = &*self.patch;
            lock.lock().unwrap().quit = true;
            wake.notify_one();
        }
        if let Some(t) = self.patch_thread.take() {
            let _ = t.join();
        }
    }
}

/// Splits Speed between Explorer's gain and the fingers' gain: Explorer's gain is at least what
/// a full desktop (plus the gap between desktops) needs from the screen's center to its margin,
/// so the fingers move as little as possible and never run out of room.
fn gains(speed: f64, hooked: bool) -> (f32, f64) {
    if !hooked {
        return (1.0, speed);
    }
    let width = unsafe { GetSystemMetrics(SM_CXSCREEN) }.max(1000) as f64;
    let room = width / 2.0 - MARGIN_X as f64;
    let explorer = speed.max(width * 1.05 / room);
    (explorer as f32, speed / explorer)
}

fn run_patcher(shared: &Shared, patch: &(Mutex<PatchControl>, Condvar)) {
    let (lock, wake) = patch;
    let mut patcher = Patcher::new();
    let report = |status: Status| {
        let mut c = lock.lock().unwrap();
        if c.status.as_ref() != Some(&status) {
            c.status = Some(status.clone());
            drop(c);
            (shared.events)(Event::Status(status));
        }
    };
    loop {
        let speed = shared.settings.lock().unwrap().speed;
        let (want, _) = gains(speed, true);
        let result = patcher.ensure(want, &|step| report(Status::Working(step.into())));
        let (status, finger) = match result {
            Ok(features) => {
                let hooked = features.gain.is_on();
                let (explorer, finger) = gains(speed, hooked);
                if hooked && let Err(e) = patcher.set_gain(explorer) {
                    eprintln!("couldn't set Explorer's gain: {e}");
                }
                (Status::Patched(features), finger)
            }
            Err(e) => (Status::Failed(e), speed),
        };
        shared.finger_gain.store(finger.to_bits(), Ordering::Relaxed);
        // A running Explorer is checked every 3s, to patch a restarted one quickly. Right after
        // sign-in Explorer may not be up yet, and the network may not be either, so those
        // failures are retried soon; any other failure waits 30s, since each try reads the 10MB
        // DLL again.
        let wait = match &status {
            Status::Failed(e) if e.starts_with("Explorer isn't running") => 2,
            Status::Failed(e) if e.starts_with("no Explorer process") => 2,
            Status::Failed(e) if e.starts_with("couldn't download symbols") => 10,
            Status::Failed(_) => 30,
            _ => 3,
        };
        let wait = Duration::from_secs(wait);
        report(status);
        let mut c = lock.lock().unwrap();
        if !c.poke && !c.quit {
            c = wake.wait_timeout(c, wait).unwrap().0;
        }
        c.poke = false;
        if c.quit {
            let keep = c.keep_on_quit;
            drop(c);
            if !keep {
                patcher.restore();
            }
            return;
        }
    }
}
