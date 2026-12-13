//! Small Win32 helpers shared by the engine's threads.

use windows::Win32::Media::timeBeginPeriod;
use windows::Win32::System::Registry::{HKEY, RRF_RT_REG_BINARY, RegGetValueW};
use windows::Win32::System::Threading::{
    ABOVE_NORMAL_PRIORITY_CLASS, GetCurrentProcess, GetCurrentThread, SetPriorityClass,
    PROCESS_POWER_THROTTLING_CURRENT_VERSION,
    PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION,
    PROCESS_POWER_THROTTLING_STATE, ProcessPowerThrottling, SetProcessInformation,
    SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL,
};
use windows::core::HSTRING;

pub fn raise_thread_priority() {
    unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL);
    }
}

/// Keeps finger frames steady once this app's window is hidden or on another desktop.
/// Windows 11 ignores a hidden process's timer resolution and slows its execution, and then
/// finger frames arrive in 15.6ms bursts; opting out of both throttles, and asking for 1ms
/// timers, avoids that (measured with the playground on Windows 11 build 26300, 2026-12-12).
pub fn opt_out_of_throttling() {
    unsafe {
        let state = PROCESS_POWER_THROTTLING_STATE {
            Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED
                | PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION,
            StateMask: 0,
        };
        let _ = SetProcessInformation(
            GetCurrentProcess(),
            ProcessPowerThrottling,
            &state as *const _ as *const _,
            size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
        );
        timeBeginPeriod(1);
        // The mouse hook runs on this process's threads, so a busy PC, as right after sign-in,
        // shouldn't keep it waiting; the process mostly sleeps, so this costs others nothing.
        let _ = SetPriorityClass(GetCurrentProcess(), ABOVE_NORMAL_PRIORITY_CLASS);
    }
}

/// Reads a binary registry value.
pub fn reg_binary(root: HKEY, key: &str, value: &str) -> Option<Vec<u8>> {
    unsafe {
        let (key, value) = (HSTRING::from(key), HSTRING::from(value));
        let mut size = 0u32;
        RegGetValueW(root, &key, &value, RRF_RT_REG_BINARY, None, None, Some(&mut size))
            .ok()
            .ok()?;
        let mut buf = vec![0u8; size as usize];
        RegGetValueW(
            root,
            &key,
            &value,
            RRF_RT_REG_BINARY,
            None,
            Some(buf.as_mut_ptr() as *mut _),
            Some(&mut size),
        )
        .ok()
        .ok()?;
        buf.truncate(size as usize);
        Some(buf)
    }
}

/// Which virtual desktop is showing, and how many there are, from Explorer's registry values.
pub fn desktop_index() -> Option<(usize, usize)> {
    use windows::Win32::System::Registry::HKEY_CURRENT_USER;
    const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\VirtualDesktops";
    let ids = reg_binary(HKEY_CURRENT_USER, KEY, "VirtualDesktopIDs")?;
    let current = reg_binary(HKEY_CURRENT_USER, KEY, "CurrentVirtualDesktop")?;
    let count = ids.len() / 16;
    let index = ids.chunks_exact(16).position(|id| id == current.as_slice())?;
    Some((index, count))
}
