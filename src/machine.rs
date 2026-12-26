//! What the PC is doing, as far as it matters for a test: none of this needs an administrator, and it only reads.

use std::path::Path;

use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, HDC, HMONITOR};
use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows::Win32::System::Power::{POWERBROADCAST_SETTING, RegisterPowerSettingNotification};
use windows::Win32::System::Services::{
    CloseServiceHandle, OpenSCManagerW, OpenServiceW, QueryServiceStatus, SC_MANAGER_CONNECT,
    SERVICE_QUERY_STATUS, SERVICE_RUNNING, SERVICE_STATUS,
};
use windows::Win32::System::StationsAndDesktops::{
    CloseDesktop, DESKTOP_CONTROL_FLAGS, DESKTOP_READOBJECTS, GetUserObjectInformationW, OpenInputDesktop,
    UOI_NAME,
};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::SystemServices::GUID_CONSOLE_DISPLAY_STATE;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DEVICE_NOTIFY_WINDOW_HANDLE, DefWindowProcW, DestroyWindow, DispatchMessageW,
    HWND_MESSAGE, MSG, PBT_POWERSETTINGCHANGE, PM_REMOVE, PeekMessageW, RegisterClassW, WINDOW_EX_STYLE,
    WINDOW_STYLE, WM_POWERBROADCAST, WNDCLASSW,
};
use windows::core::{BOOL, HSTRING, PCWSTR, Result, w};

pub struct Memory {
    /// RAM that nothing uses.
    pub free: u64,
    /// What can still be promised to programs, RAM and page file together. A build fails when this runs out.
    pub to_commit: u64,
}

pub fn memory() -> Result<Memory> {
    let mut status = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    unsafe { GlobalMemoryStatusEx(&mut status) }?;
    Ok(Memory {
        free: status.ullAvailPhys,
        to_commit: status.ullAvailPageFile,
    })
}

/// Bytes free for the user on the drive of this folder.
pub fn disk_free(folder: &Path) -> Result<u64> {
    let mut free = 0;
    let folder = HSTRING::from(folder.as_os_str());
    unsafe { GetDiskFreeSpaceExW(&folder, Some(&mut free), None, None) }?;
    Ok(free)
}

/// A service or a driver of this name runs.
pub fn service_runs(name: &str) -> bool {
    let name = HSTRING::from(name);
    unsafe {
        let Ok(all) = OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_CONNECT) else {
            return false;
        };
        let runs = OpenServiceW(all, &name, SERVICE_QUERY_STATUS).is_ok_and(|service| {
            let mut status = SERVICE_STATUS::default();
            let asked = QueryServiceStatus(service, &mut status).is_ok();
            let _ = CloseServiceHandle(service);
            asked && status.dwCurrentState == SERVICE_RUNNING
        });
        let _ = CloseServiceHandle(all);
        runs
    }
}

/// Every monitor: where it is, and its dots per inch. 96 is a scale of 100 %.
pub fn monitors() -> Vec<(RECT, u32)> {
    unsafe extern "system" fn look(monitor: HMONITOR, _: HDC, place: *mut RECT, found: LPARAM) -> BOOL {
        let (mut across, mut down) = (96, 96);
        let _ = unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut across, &mut down) };
        unsafe { &mut *(found.0 as *mut Vec<(RECT, u32)>) }.push((unsafe { *place }, across));
        true.into()
    }
    let mut found: Vec<(RECT, u32)> = Vec::new();
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(look), LPARAM((&raw mut found) as isize)) };
    found
}

#[derive(Debug, PartialEq)]
pub enum Screen {
    On,
    Off,
    Locked,
}

/// What the user's screen is doing. Windows draws and times things differently when nobody can see them.
pub fn screen() -> Screen {
    if locked() {
        Screen::Locked
    } else if powered() {
        Screen::On
    } else {
        Screen::Off
    }
}

/// The desktop that takes the input is not the user's own while the PC is locked.
fn locked() -> bool {
    let mut name = [0u16; 64];
    unsafe {
        let flags = DESKTOP_CONTROL_FLAGS(0);
        let Ok(desktop) = OpenInputDesktop(flags, false, DESKTOP_READOBJECTS) else {
            return true;
        };
        let size = size_of_val(&name) as u32;
        let buffer = Some(name.as_mut_ptr().cast());
        let _ = GetUserObjectInformationW(HANDLE(desktop.0), UOI_NAME, buffer, size, None);
        let _ = CloseDesktop(desktop);
    }
    String::from_utf16_lossy(&name).trim_end_matches('\0') != "Default"
}

/// Windows tells a window that asks for it at once whether the screen has power. Without an answer it is taken to
/// have it.
fn powered() -> bool {
    use std::cell::Cell;
    thread_local!(static STATE: Cell<Option<u8>> = const { Cell::new(None) });
    extern "system" fn hear(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if message == WM_POWERBROADCAST && wparam.0 == PBT_POWERSETTINGCHANGE as usize {
            let setting = unsafe { &*(lparam.0 as *const POWERBROADCAST_SETTING) };
            if setting.PowerSetting == GUID_CONSOLE_DISPLAY_STATE {
                STATE.set(Some(setting.Data[0]));
            }
        }
        unsafe { DefWindowProcW(window, message, wparam, lparam) }
    }
    unsafe {
        let class = WNDCLASSW {
            lpfnWndProc: Some(hear),
            lpszClassName: w!("ferb-power"),
            ..Default::default()
        };
        RegisterClassW(&class);
        let (kind, style) = (WINDOW_EX_STYLE(0), WINDOW_STYLE(0));
        let Ok(window) = CreateWindowExW(
            kind,
            class.lpszClassName,
            w!(""),
            style,
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            None,
            None,
        ) else {
            return true;
        };
        let _ = RegisterPowerSettingNotification(
            HANDLE(window.0),
            &GUID_CONSOLE_DISPLAY_STATE,
            DEVICE_NOTIFY_WINDOW_HANDLE,
        );
        let mut message = MSG::default();
        for _ in 0..50 {
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&message);
            }
            if STATE.get().is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let _ = DestroyWindow(window);
    }
    // 0 is off, 1 on, 2 dimmed.
    STATE.get() != Some(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_service_that_runs_is_told_from_one_that_does_not() {
        // Every Windows has its event log running.
        assert!(service_runs("EventLog"));
        assert!(!service_runs("ferb-no-such-service"));
        // And some that are there and are stopped, whichever those are on this PC.
        let script = "(Get-Service | Where-Object Status -eq Stopped | Select-Object -First 5).Name";
        let mut ask = std::process::Command::new("powershell");
        let asked = ask.args(["-NoProfile", "-Command", script]).output().unwrap();
        let stopped = String::from_utf8_lossy(&asked.stdout);
        assert!(stopped.lines().count() > 0, "no stopped service to try");
        for name in stopped.lines() {
            assert!(!service_runs(name.trim()), "{name} is stopped");
        }
    }
}
