//! One copy at a time: a second start asks the first to show its window, then exits.

use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{
    CreateEventW, CreateMutexW, EVENT_MODIFY_STATE, INFINITE, OpenEventW, SetEvent,
    WaitForSingleObject,
};
use windows::core::w;

pub struct Instance {
    _mutex: HANDLE,
    show: HANDLE,
}

unsafe impl Send for Instance {}

impl Instance {
    /// This copy's claim, or `None` after asking the running copy to show its window.
    pub fn acquire() -> Option<Instance> {
        unsafe {
            let mutex = CreateMutexW(None, true, w!("Local\\WindowsSwipeFix.Instance")).ok()?;
            if GetLastError() == ERROR_ALREADY_EXISTS {
                if let Ok(event) = OpenEventW(EVENT_MODIFY_STATE, false, w!("Local\\WindowsSwipeFix.Show")) {
                    let _ = SetEvent(event);
                    let _ = CloseHandle(event);
                }
                let _ = CloseHandle(mutex);
                return None;
            }
            let show = CreateEventW(None, false, false, w!("Local\\WindowsSwipeFix.Show")).ok()?;
            Some(Instance {
                _mutex: mutex,
                show,
            })
        }
    }

    /// Runs `on_show` on a thread of its own each time another copy starts.
    pub fn on_show(self, on_show: impl Fn() + Send + 'static) {
        std::thread::Builder::new()
            .name("instance".into())
            .spawn(move || {
                let me = self;
                loop {
                    if unsafe { WaitForSingleObject(me.show, INFINITE) } != WAIT_OBJECT_0 {
                        return;
                    }
                    on_show();
                }
            })
            .expect("the instance thread should start");
    }
}
