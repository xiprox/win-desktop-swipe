//! Reading and writing Explorer's memory.

use std::ffi::c_void;

use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_TIMEOUT};
use windows::Win32::System::Diagnostics::Debug::{
    FlushInstructionCache, ReadProcessMemory, WriteProcessMemory,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, MODULEENTRY32W, Module32FirstW, Module32NextW, PROCESSENTRY32W,
    Process32FirstW, Process32NextW, TH32CS_SNAPMODULE, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Memory::{
    MEM_COMMIT, MEM_FREE, MEM_RESERVE, MEMORY_BASIC_INFORMATION, PAGE_EXECUTE_READWRITE,
    PAGE_PROTECTION_FLAGS, VirtualAllocEx, VirtualProtectEx, VirtualQueryEx,
};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_QUERY_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_VM_OPERATION,
    PROCESS_VM_READ, PROCESS_VM_WRITE, WaitForSingleObject,
};
use windows::Win32::UI::WindowsAndMessaging::{GetShellWindow, GetWindowThreadProcessId};

pub struct Remote {
    process: HANDLE,
}

/// A DLL loaded in a process: where, and the file it came from.
pub struct Module {
    pub base: usize,
    pub path: String,
}

unsafe impl Send for Remote {}

impl Drop for Remote {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.process);
        }
    }
}

fn wide_str(w: &[u16]) -> String {
    let end = w.iter().position(|&c| c == 0).unwrap_or(w.len());
    String::from_utf16_lossy(&w[..end])
}

/// The Explorer process that runs the shell, with `dll` loaded. That's the shell window's
/// process, or failing that any explorer.exe that has it.
pub fn find_explorer(dll: &str) -> Result<(u32, Module), String> {
    let mut candidates = Vec::new();
    unsafe {
        let shell = GetShellWindow();
        if !shell.is_invalid() {
            let mut pid = 0;
            GetWindowThreadProcessId(shell, Some(&mut pid));
            if pid != 0 {
                candidates.push(pid);
            }
        }
    }
    candidates.extend(explorer_pids());
    if candidates.is_empty() {
        return Err("Explorer isn't running".into());
    }
    for pid in candidates {
        if let Some(module) = find_module(pid, dll) {
            return Ok((pid, module));
        }
    }
    Err(format!("no Explorer process has {dll} loaded"))
}

fn explorer_pids() -> Vec<u32> {
    let mut pids = Vec::new();
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return pids;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut ok = Process32FirstW(snap, &mut entry).is_ok();
        while ok {
            if wide_str(&entry.szExeFile).eq_ignore_ascii_case("explorer.exe") {
                pids.push(entry.th32ProcessID);
            }
            ok = Process32NextW(snap, &mut entry).is_ok();
        }
        let _ = CloseHandle(snap);
    }
    pids
}

fn find_module(pid: u32, dll: &str) -> Option<Module> {
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPMODULE, pid).ok()?;
        let mut entry = MODULEENTRY32W {
            dwSize: size_of::<MODULEENTRY32W>() as u32,
            ..Default::default()
        };
        let mut found = None;
        let mut ok = Module32FirstW(snap, &mut entry).is_ok();
        while ok {
            if wide_str(&entry.szModule).eq_ignore_ascii_case(dll) {
                found = Some(Module {
                    base: entry.modBaseAddr as usize,
                    path: wide_str(&entry.szExePath),
                });
                break;
            }
            ok = Module32NextW(snap, &mut entry).is_ok();
        }
        let _ = CloseHandle(snap);
        found
    }
}

impl Remote {
    pub fn open(pid: u32) -> Result<Remote, String> {
        let access = PROCESS_VM_OPERATION
            | PROCESS_VM_READ
            | PROCESS_VM_WRITE
            | PROCESS_QUERY_INFORMATION
            | PROCESS_SYNCHRONIZE;
        let process = unsafe { OpenProcess(access, false, pid) }
            .map_err(|e| format!("couldn't open Explorer: {e}"))?;
        Ok(Remote { process })
    }

    pub fn is_alive(&self) -> bool {
        unsafe { WaitForSingleObject(self.process, 0) == WAIT_TIMEOUT }
    }

    pub fn read(&self, addr: usize, len: usize) -> Result<Vec<u8>, String> {
        let mut buf = vec![0u8; len];
        unsafe {
            ReadProcessMemory(
                self.process,
                addr as *const c_void,
                buf.as_mut_ptr() as *mut c_void,
                len,
                None,
            )
        }
        .map_err(|e| format!("couldn't read Explorer's memory at {addr:#x}: {e}"))?;
        Ok(buf)
    }

    /// Writes code or read-only data: makes the bytes writable for the write, then restores their
    /// protection and flushes the instruction cache.
    pub fn write_protected(&self, addr: usize, bytes: &[u8]) -> Result<(), String> {
        unsafe {
            let mut old = PAGE_PROTECTION_FLAGS(0);
            VirtualProtectEx(
                self.process,
                addr as *const c_void,
                bytes.len(),
                PAGE_EXECUTE_READWRITE,
                &mut old,
            )
            .map_err(|e| format!("couldn't unprotect Explorer's code: {e}"))?;
            let written = WriteProcessMemory(
                self.process,
                addr as *const c_void,
                bytes.as_ptr() as *const c_void,
                bytes.len(),
                None,
            );
            let mut ignored = PAGE_PROTECTION_FLAGS(0);
            let _ = VirtualProtectEx(
                self.process,
                addr as *const c_void,
                bytes.len(),
                old,
                &mut ignored,
            );
            written.map_err(|e| format!("couldn't write Explorer's code: {e}"))?;
            let _ = FlushInstructionCache(self.process, Some(addr as *const c_void), bytes.len());
        }
        Ok(())
    }

    /// Writes to memory this app allocated, which is already writable.
    pub fn write(&self, addr: usize, bytes: &[u8]) -> Result<(), String> {
        unsafe {
            WriteProcessMemory(
                self.process,
                addr as *const c_void,
                bytes.as_ptr() as *const c_void,
                bytes.len(),
                None,
            )
            .map_err(|e| format!("couldn't write Explorer's memory: {e}"))?;
            let _ = FlushInstructionCache(self.process, Some(addr as *const c_void), bytes.len());
        }
        Ok(())
    }

    /// Allocates executable memory within reach of a 5-byte jump from `near`: it walks Explorer's
    /// address space outward from `near` and takes the first free 64KB-aligned block.
    pub fn alloc_near(&self, near: usize, size: usize) -> Result<usize, String> {
        const REACH: usize = 0x7FF0_0000;
        const GRAIN: usize = 0x1_0000;
        let low = near.saturating_sub(REACH).max(GRAIN);
        let high = near.saturating_add(REACH);
        let mut addr = low;
        let mut candidates = Vec::new();
        while addr < high {
            let mut info = MEMORY_BASIC_INFORMATION::default();
            let got = unsafe {
                VirtualQueryEx(
                    self.process,
                    Some(addr as *const c_void),
                    &mut info,
                    size_of::<MEMORY_BASIC_INFORMATION>(),
                )
            };
            if got == 0 {
                break;
            }
            let start = info.BaseAddress as usize;
            let end = start + info.RegionSize;
            if info.State == MEM_FREE {
                let aligned = start.div_ceil(GRAIN) * GRAIN;
                if aligned + size <= end {
                    candidates.push(aligned);
                }
            }
            addr = end.max(addr + GRAIN);
        }
        candidates.sort_by_key(|&c| c.abs_diff(near));
        for c in candidates {
            if c.abs_diff(near) + size >= REACH {
                break;
            }
            let p = unsafe {
                VirtualAllocEx(
                    self.process,
                    Some(c as *const c_void),
                    size,
                    MEM_COMMIT | MEM_RESERVE,
                    PAGE_EXECUTE_READWRITE,
                )
            };
            if !p.is_null() {
                return Ok(p as usize);
            }
        }
        Err("no free memory near twinui.pcshell.dll".into())
    }
}
