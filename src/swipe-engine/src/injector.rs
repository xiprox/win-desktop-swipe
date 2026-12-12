//! The fake touchscreen and its four fingers. A thread of its own sends a frame every 4ms, so
//! the fingers move at a steady rate whatever the hook thread is doing.

use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{POINT, RECT};
use windows::Win32::UI::Controls::{
    CreateSyntheticPointerDevice, DestroySyntheticPointerDevice, HSYNTHETICPOINTERDEVICE,
    POINTER_FEEDBACK_NONE, POINTER_TYPE_INFO, POINTER_TYPE_INFO_0,
};
use windows::Win32::UI::Input::Pointer::{
    InjectSyntheticPointerInput, POINTER_FLAG_DOWN, POINTER_FLAG_INCONTACT, POINTER_FLAG_INRANGE,
    POINTER_FLAG_UP, POINTER_FLAG_UPDATE, POINTER_FLAGS, POINTER_INFO, POINTER_TOUCH_INFO,
};
use windows::Win32::UI::WindowsAndMessaging::{
    PT_TOUCH, TOUCH_MASK_CONTACTAREA, TOUCH_MASK_ORIENTATION, TOUCH_MASK_PRESSURE,
};

const FRAME: Duration = Duration::from_millis(4);
/// Windows thinks a touchscreen is attached while the device exists, so it goes after this long
/// without a gesture.
const REMOVE_WHEN_IDLE: Duration = Duration::from_millis(1500);
/// A click lifts the fingers only once they've been still this long. Explorer decides a flick by
/// the fastest speed in its last ~150ms (15 buckets of 10ms), and that includes the 17px push the
/// fingers make when they go down, so lifting sooner reads as a flick and switches desktops.
const QUIET: Duration = Duration::from_millis(155);
/// Four fingers side by side, staggered like a hand, in pixels from the anchor.
const FINGERS: [(i32, i32); 4] = [(-150, 30), (-50, 0), (50, 8), (150, 40)];

type AfterLift = Box<dyn FnOnce() + Send>;

#[derive(Default)]
struct Commands {
    start: Option<(i32, i32)>,
    target: (i32, i32),
    /// Where to lift, whether to wait for the fingers to be still first, and what to run after.
    release: Option<((i32, i32), bool, Option<AfterLift>)>,
    quit: bool,
}

pub struct Injector {
    shared: Arc<(Mutex<Commands>, Condvar)>,
    thread: Option<JoinHandle<()>>,
}

impl Injector {
    pub fn start() -> Injector {
        let shared = Arc::new((Mutex::new(Commands::default()), Condvar::new()));
        let s = shared.clone();
        let thread = std::thread::Builder::new()
            .name("touch injector".into())
            .spawn(move || {
                crate::win::raise_thread_priority();
                run(&s);
            })
            .expect("the injector thread should start");
        Injector {
            shared,
            thread: Some(thread),
        }
    }

    fn with<R>(&self, f: impl FnOnce(&mut Commands) -> R) -> R {
        let (lock, wake) = &*self.shared;
        let r = f(&mut lock.lock().unwrap());
        wake.notify_one();
        r
    }

    /// Fingers down with the cluster's anchor at (x, y), in screen pixels.
    pub fn begin(&self, x: i32, y: i32) {
        self.with(|c| {
            c.start = Some((x, y));
            c.target = (x, y);
        });
    }

    pub fn move_to(&self, x: i32, y: i32) {
        let (lock, _) = &*self.shared;
        lock.lock().unwrap().target = (x, y);
    }

    /// Lift where the fingers are now.
    pub fn end(&self) {
        self.with(|c| c.release = Some((c.target, false, None)));
    }

    /// Hold the fingers still for `QUIET`, lift, then run `after`.
    pub fn end_quietly(&self, after: Option<AfterLift>) {
        self.with(|c| c.release = Some((c.target, true, after)));
    }
}

impl Drop for Injector {
    fn drop(&mut self) {
        self.with(|c| c.quit = true);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

struct Device(HSYNTHETICPOINTERDEVICE);

impl Drop for Device {
    fn drop(&mut self) {
        unsafe { DestroySyntheticPointerDevice(self.0) };
    }
}

fn run(shared: &(Mutex<Commands>, Condvar)) {
    let (lock, wake) = shared;
    let mut device: Option<Device> = None;
    let mut idle_since = Instant::now();
    let mut active = false;
    let mut last = (0, 0);
    let mut last_move = Instant::now();
    let mut next = Instant::now();

    loop {
        if !active {
            let mut c = lock.lock().unwrap();
            if c.quit {
                break;
            }
            let Some(down) = c.start.take() else {
                if device.is_some() && idle_since.elapsed() > REMOVE_WHEN_IDLE {
                    device = None;
                }
                let wait = if device.is_some() { 100 } else { 1000 };
                let _ = wake.wait_timeout(c, Duration::from_millis(wait));
                continue;
            };
            // A release queued before this frame stays queued: a press shorter than one frame
            // still puts the fingers down and lifts them.
            drop(c);
            let started = (|| {
                if device.is_none() {
                    device = Some(create_device()?);
                }
                frame(device.as_ref().unwrap(), down, contact(POINTER_FLAG_DOWN))
            })();
            if let Err(e) = started {
                eprintln!("touch injection: {e}");
                device = None;
                continue;
            }
            active = true;
            last = down;
            last_move = Instant::now();
            next = Instant::now() + FRAME;
            continue;
        }

        wait_until(next);
        next += FRAME;
        let now = Instant::now();
        if now > next {
            // Fell behind: skip ahead rather than send a burst of frames to catch up.
            next = now + FRAME;
        }
        let (target, release, quit) = {
            let mut c = lock.lock().unwrap();
            (c.target, c.release.take(), c.quit)
        };
        let dev = device.as_ref().unwrap();
        let result = (|| {
            if let Some((at, quietly, after)) = release {
                if quietly {
                    while last_move.elapsed() < QUIET && !quit {
                        frame(dev, at, contact(POINTER_FLAG_UPDATE))?;
                        wait_until(Instant::now() + FRAME);
                    }
                } else if at != last {
                    frame(dev, at, contact(POINTER_FLAG_UPDATE))?;
                }
                frame(dev, at, POINTER_FLAG_UP)?;
                active = false;
                idle_since = Instant::now();
                if let Some(after) = after {
                    after();
                }
                return Ok(());
            }
            frame(dev, target, contact(POINTER_FLAG_UPDATE))?;
            if target != last {
                last = target;
                last_move = Instant::now();
            }
            Ok::<(), String>(())
        })();
        if let Err(e) = result {
            eprintln!("touch injection: {e}");
            active = false;
            idle_since = Instant::now();
            device = None;
        }
        if quit {
            break;
        }
    }
    if active && let Some(dev) = &device {
        let _ = frame(dev, last, POINTER_FLAG_UP);
    }
}

fn contact(flag: POINTER_FLAGS) -> POINTER_FLAGS {
    flag | POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT
}

fn create_device() -> Result<Device, String> {
    unsafe { CreateSyntheticPointerDevice(PT_TOUCH, 10, POINTER_FEEDBACK_NONE) }
        .map(Device)
        .map_err(|e| format!("CreateSyntheticPointerDevice failed: {e}"))
}

fn frame(device: &Device, (x, y): (i32, i32), flags: POINTER_FLAGS) -> Result<(), String> {
    let mut frame = [POINTER_TYPE_INFO::default(); FINGERS.len()];
    for (i, (dx, dy)) in FINGERS.iter().enumerate() {
        let (px, py) = (x + dx, y + dy);
        frame[i] = POINTER_TYPE_INFO {
            r#type: PT_TOUCH,
            Anonymous: POINTER_TYPE_INFO_0 {
                touchInfo: POINTER_TOUCH_INFO {
                    pointerInfo: POINTER_INFO {
                        pointerType: PT_TOUCH,
                        pointerId: i as u32,
                        pointerFlags: flags,
                        ptPixelLocation: POINT { x: px, y: py },
                        ..Default::default()
                    },
                    touchMask: TOUCH_MASK_CONTACTAREA
                        | TOUCH_MASK_ORIENTATION
                        | TOUCH_MASK_PRESSURE,
                    rcContact: RECT {
                        left: px - 12,
                        top: py - 12,
                        right: px + 12,
                        bottom: py + 12,
                    },
                    orientation: 90,
                    pressure: 32000,
                    ..Default::default()
                },
            },
        };
    }
    unsafe { InjectSyntheticPointerInput(device.0, &frame) }
        .map_err(|e| format!("InjectSyntheticPointerInput failed (flags {:#x}): {e}", flags.0))
}

/// Sleeps most of the way, then spins, for frame times within a fraction of a millisecond.
fn wait_until(t: Instant) {
    loop {
        let now = Instant::now();
        if now >= t {
            return;
        }
        let left = t - now;
        if left > Duration::from_millis(2) {
            std::thread::sleep(Duration::from_millis(1));
        } else {
            std::hint::spin_loop();
        }
    }
}
