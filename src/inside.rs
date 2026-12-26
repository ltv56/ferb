//! What a command needs that a test calls from the desktop of its run. Outside of one there are only the windows of
//! the user, and nothing may be done to them.

use ferb::pointer::{Pointer, VARIABLE};
use windows::Win32::Foundation::{HANDLE, HWND};
use windows::Win32::System::StationsAndDesktops::{GetThreadDesktop, GetUserObjectInformationW, UOI_NAME};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, IsWindowVisible};
use windows::core::{HSTRING, PCWSTR};

use crate::Stop;

/// The pointer of the run this process is in. From here on places are real pixels, at any scale of the screen.
pub fn run_pointer() -> Result<Pointer, Stop> {
    let refused = || "this can only be done inside `ferb run`";
    let name = std::env::var(VARIABLE).map_err(|_| refused())?;
    // The variable can leak to a process on the desktop of the user.
    if desktop_name().map_err(|error| error.message())? != name {
        return Err(refused().into());
    }
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let cannot =
        |error: windows::core::Error| format!("cannot reach the pointer of this run: {}", error.message());
    Ok(Pointer::open(&name).map_err(cannot)?)
}

fn desktop_name() -> windows::core::Result<String> {
    let mut name = [0u16; 256];
    unsafe {
        let desktop = GetThreadDesktop(GetCurrentThreadId())?;
        let size = size_of_val(&name) as u32;
        GetUserObjectInformationW(
            HANDLE(desktop.0),
            UOI_NAME,
            Some(name.as_mut_ptr().cast()),
            size,
            None,
        )?;
    }
    Ok(String::from_utf16_lossy(&name).trim_end_matches('\0').to_owned())
}

/// The window on this desktop that has this title, or else this class, and is shown.
pub fn window(name: &str) -> Option<HWND> {
    let name = HSTRING::from(name);
    let shown = |window: windows::core::Result<HWND>| {
        window
            .ok()
            .filter(|window| unsafe { IsWindowVisible(*window) }.as_bool())
    };
    shown(unsafe { FindWindowW(PCWSTR::null(), &name) })
        .or_else(|| shown(unsafe { FindWindowW(&name, PCWSTR::null()) }))
}
