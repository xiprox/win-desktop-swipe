//! Logitech buttons that Logi Options+ keeps from Windows, such as the MX Master's top button.
//!
//! Options+ takes over ("diverts") a button whenever it's set to anything custom, "Do nothing"
//! included: the mouse then reports the button only as a HID++ notification on Logitech's vendor
//! HID collection, and Windows' input stack never hears of it. Windows hands every input report on
//! a HID collection to every handle open on it, so this module opens the same collections Options+
//! does and reads the notifications alongside it. It sends only one kind of request, IRoot's
//! getFeature, to learn which feature index the mouse uses for REPROG_CONTROLS_V4 (0x1B04); it never
//! changes the mouse's settings. A button Options+ doesn't divert isn't reported this way, and needs
//! no help: Windows sees it as an ordinary button.
//! (HID++ 2.0 framing and feature 0x1B04's divertedButtonsEvent as Solaar implements them. An MX
//! Master 3 over Bluetooth, with Options+ running, answered getFeature with index 9, and its top
//! button bound and held as a trigger, measured on 2026-12-12.)

use std::collections::{HashMap, HashSet};
use std::ffi::CString;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use hidapi::{HidApi, HidDevice};

const LOGITECH: u16 = 0x046D;
/// HID++ long reports: report ID, device index, feature index, function and software ID, then 16
/// bytes of parameters.
const LONG: u8 = 0x11;
const LONG_LEN: usize = 20;
const REPROG_CONTROLS_V4: u16 = 0x1B04;
/// Marks this app's requests, so a response to Options+ is never taken for ours. HID++ notifications
/// carry software ID 0.
const SOFTWARE_ID: u8 = 0x0B;
const RESCAN: Duration = Duration::from_secs(5);
const RETRY_QUERY: Duration = Duration::from_secs(10);
const REPLY_TIMEOUT: Duration = Duration::from_millis(400);

type OnButton = Arc<dyn Fn(u16, bool) + Send + Sync>;

/// A button's name, from Logitech's control IDs (CIDs).
pub fn button_name(cid: u16) -> String {
    match cid {
        0x0052 => "Middle button".into(),
        0x0053 => "Back button".into(),
        0x0056 => "Forward button".into(),
        0x00C3 => "Gesture button".into(),
        0x00C4 => "Top button".into(),
        0x00D7 => "Gesture button".into(),
        _ => format!("Logitech button {cid:#06X}"),
    }
}

/// Starts listening on every Logitech HID++ collection, now and as receivers and mice appear.
/// `on_button` hears each diverted button going down (true) or up (false), on the listener's
/// threads.
pub(crate) fn start(on_button: impl Fn(u16, bool) + Send + Sync + 'static) {
    let on_button: OnButton = Arc::new(on_button);
    std::thread::Builder::new()
        .name("logitech".into())
        .spawn(move || scan(on_button, false))
        .expect("the Logitech thread should start");
}

/// Prints what the listener finds and every button it hears, for `seconds`.
pub fn diagnose(seconds: u64) {
    let on_button: OnButton = Arc::new(|cid, down| {
        println!(
            "{} {} ({cid:#06X})",
            button_name(cid),
            if down { "down" } else { "up" }
        )
    });
    std::thread::spawn(move || scan(on_button, true));
    std::thread::sleep(Duration::from_secs(seconds));
}

/// Opens each Logitech HID++ long-report collection that has no reader yet, every few seconds.
fn scan(on_button: OnButton, verbose: bool) {
    let open: Arc<Mutex<HashSet<CString>>> = Arc::default();
    loop {
        if let Ok(api) = HidApi::new() {
            for info in api.device_list() {
                if info.vendor_id() != LOGITECH {
                    continue;
                }
                // A receiver (Bolt, Unifying, Lightspeed) relays up to six devices; a mouse paired
                // over Bluetooth speaks for itself as device 0xFF.
                let indexes: Vec<u8> = match (info.usage_page(), info.usage()) {
                    (0xFF00, 0x0002) => (1..=6).collect(),
                    (0xFF43, 0x0202) => vec![0xFF],
                    _ => continue,
                };
                let path = info.path().to_owned();
                if open.lock().unwrap().contains(&path) {
                    continue;
                }
                let Ok(device) = api.open_path(&path) else {
                    continue;
                };
                if verbose {
                    println!(
                        "opened {} ({:04X}:{:04X}, usage {:04X}:{:04X})",
                        info.product_string().unwrap_or("?"),
                        info.vendor_id(),
                        info.product_id(),
                        info.usage_page(),
                        info.usage()
                    );
                }
                open.lock().unwrap().insert(path.clone());
                let (open, on_button) = (open.clone(), on_button.clone());
                let _ = std::thread::Builder::new()
                    .name("logitech reader".into())
                    .spawn(move || {
                        Reader {
                            device,
                            indexes,
                            features: HashMap::new(),
                            pressed: HashMap::new(),
                            on_button,
                            verbose,
                        }
                        .run();
                        open.lock().unwrap().remove(&path);
                    });
            }
        }
        std::thread::sleep(RESCAN);
    }
}

struct Reader {
    device: HidDevice,
    indexes: Vec<u8>,
    /// Device index to the feature index of REPROG_CONTROLS_V4 on that device.
    features: HashMap<u8, u8>,
    /// Device index to the diverted buttons it last reported held.
    pressed: HashMap<u8, Vec<u16>>,
    on_button: OnButton,
    verbose: bool,
}

impl Reader {
    /// Reads until the device goes away. A device that's asleep or switched off doesn't answer
    /// getFeature, so devices without a known feature index are asked again every few seconds.
    fn run(&mut self) {
        let mut next_query = Instant::now();
        let mut buf = [0u8; 64];
        loop {
            if Instant::now() >= next_query {
                for idx in self.indexes.clone() {
                    if !self.features.contains_key(&idx)
                        && let Some(feature) = self.get_feature(idx, REPROG_CONTROLS_V4)
                    {
                        if self.verbose {
                            println!("device {idx:#04X}: reprogrammable controls at feature index {feature}");
                        }
                        self.features.insert(idx, feature);
                    }
                }
                next_query = Instant::now() + RETRY_QUERY;
            }
            match self.device.read_timeout(&mut buf, 1000) {
                Ok(0) => {}
                Ok(n) => self.handle(&buf[..n]),
                Err(_) => return,
            }
        }
    }

    /// Handles a divertedButtonsEvent: function 0 of feature 0x1B04, listing up to four held
    /// buttons as big-endian CIDs. A button is down when it joins the list and up when it leaves.
    fn handle(&mut self, report: &[u8]) {
        if report.len() < 12 || report[0] != LONG || report[3] != 0x00 {
            return;
        }
        let idx = report[1];
        if self.features.get(&idx) != Some(&report[2]) {
            return;
        }
        let now: Vec<u16> = report[4..12]
            .chunks_exact(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .filter(|&cid| cid != 0)
            .collect();
        let before = self.pressed.insert(idx, now.clone()).unwrap_or_default();
        for &cid in now.iter().filter(|c| !before.contains(c)) {
            (self.on_button)(cid, true);
        }
        for &cid in before.iter().filter(|c| !now.contains(c)) {
            (self.on_button)(cid, false);
        }
    }

    /// IRoot.getFeature (feature index 0, function 0): the index device `idx` uses for `feature`,
    /// or None if it doesn't have it or doesn't answer. Other reports read while waiting are
    /// handled as usual.
    fn get_feature(&mut self, idx: u8, feature: u16) -> Option<u8> {
        let mut request = [0u8; LONG_LEN];
        request[0] = LONG;
        request[1] = idx;
        request[3] = SOFTWARE_ID;
        request[4..6].copy_from_slice(&feature.to_be_bytes());
        self.device.write(&request).ok()?;
        let deadline = Instant::now() + REPLY_TIMEOUT;
        let mut buf = [0u8; 64];
        while let Some(left) = deadline.checked_duration_since(Instant::now()) {
            let n = self
                .device
                .read_timeout(&mut buf, left.as_millis().max(1) as i32)
                .ok()?;
            let r = &buf[..n];
            if n < 7 || r[0] != LONG || r[1] != idx {
                self.handle(r);
                continue;
            }
            if r[2] == 0x00 && r[3] == SOFTWARE_ID {
                // Index 0 means the device doesn't have the feature.
                return (r[4] != 0).then_some(r[4]);
            }
            if r[2] == 0xFF && r[3] == 0x00 && r[4] == SOFTWARE_ID {
                return None; // a HID++ 2.0 error for this request
            }
            self.handle(r);
        }
        None
    }
}
