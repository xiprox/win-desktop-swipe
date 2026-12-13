//! "Start with Windows": a Task Scheduler task that starts this program in the tray when you sign
//! in.
//!
//! A logon task rather than a value under the Run key, because Windows starts Run-key programs
//! late on purpose, once the desktop has settled after sign-in, while a logon task starts as you
//! sign in. Task Scheduler runs a task at priority 7 (below normal) unless the task says
//! otherwise, so this one asks for 4 (normal); the program then raises itself to above normal.
//! (Task priority: Task Scheduler schema, Priority element. The Run-key delay is unverified here,
//! beyond the app taking long to appear after sign-in.)

use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};

use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, RRF_RT_REG_SZ, RegCloseKey, RegDeleteValueW,
    RegGetValueW, RegOpenKeyExW,
};
use windows::core::HSTRING;

/// The task's name in Task Scheduler's library.
const TASK: &str = crate::APP_NAME;
/// The argument the task passes, so a start at sign-in opens no window.
pub const BACKGROUND_ARG: &str = "--background";
/// Keeps schtasks.exe from flashing a console window.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

fn schtasks(args: &[&str]) -> bool {
    Command::new("schtasks.exe")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .is_ok_and(|s| s.success())
}

pub fn is_enabled() -> bool {
    schtasks(&["/Query", "/TN", TASK])
}

pub fn set_enabled(on: bool) -> Result<(), String> {
    if !on {
        return if !is_enabled() || schtasks(&["/Delete", "/TN", TASK, "/F"]) {
            Ok(())
        } else {
            Err("Task Scheduler wouldn't remove the task".into())
        };
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let path = std::env::temp_dir().join(format!("{TASK}.task.xml"));
    // schtasks reads the XML as UTF-16, as Task Scheduler writes its own exports.
    let mut bytes = vec![0xFF, 0xFE];
    for unit in task_xml(&exe.display().to_string()).encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
    let made = schtasks(&["/Create", "/TN", TASK, "/XML", &path.display().to_string(), "/F"]);
    let _ = std::fs::remove_file(&path);
    if made {
        Ok(())
    } else {
        Err("Task Scheduler wouldn't make the task".into())
    }
}

/// Moves a Run-key entry, under this name or an old one, to a task, and points an existing task
/// at this program if it names another (a build moved, or the app installed elsewhere).
/// Returns whether the app starts with Windows, from the one Task Scheduler query it makes.
pub fn migrate() -> bool {
    let mut had_run_value = false;
    for name in std::iter::once(crate::APP_NAME).chain(crate::OLD_APP_NAMES) {
        if has_run_value(name) {
            delete_run_value(name);
            had_run_value = true;
        }
    }
    let task = Command::new("schtasks.exe")
        .args(["/Query", "/TN", TASK, "/XML"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned());
    let exe = std::env::current_exe()
        .map(|p| escape(&p.display().to_string()))
        .unwrap_or_default();
    let points_here = task.as_deref().is_some_and(|xml| xml.contains(&exe));
    if had_run_value || (task.is_some() && !points_here) {
        set_enabled(true).is_ok()
    } else {
        task.is_some()
    }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn task_xml(exe: &str) -> String {
    // The task runs as you, without elevation, and only while you're signed in.
    let user = match (std::env::var("USERDOMAIN"), std::env::var("USERNAME")) {
        (Ok(domain), Ok(name)) => format!("<UserId>{}</UserId>", escape(&format!("{domain}\\{name}"))),
        _ => String::new(),
    };
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Description>Starts {name} in the notification area when you sign in.</Description>
  </RegistrationInfo>
  <Triggers>
    <LogonTrigger>
      <Enabled>true</Enabled>
      {user}
    </LogonTrigger>
  </Triggers>
  <Principals>
    <Principal id="Author">
      {user}
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>LeastPrivilege</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowHardTerminate>true</AllowHardTerminate>
    <StartWhenAvailable>false</StartWhenAvailable>
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <Enabled>true</Enabled>
    <Hidden>false</Hidden>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>4</Priority>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>"{exe}"</Command>
      <Arguments>{arg}</Arguments>
    </Exec>
  </Actions>
</Task>
"#,
        name = escape(crate::APP_NAME),
        exe = escape(exe),
        arg = BACKGROUND_ARG,
    )
}

fn has_run_value(name: &str) -> bool {
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(RUN),
            &HSTRING::from(name),
            RRF_RT_REG_SZ,
            None,
            None,
            None,
        )
        .is_ok()
    }
}

fn delete_run_value(name: &str) {
    unsafe {
        let mut key = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, &HSTRING::from(RUN), None, KEY_SET_VALUE, &mut key)
            .is_ok()
        {
            let _ = RegDeleteValueW(key, &HSTRING::from(name));
            let _ = RegCloseKey(key);
        }
    }
}
