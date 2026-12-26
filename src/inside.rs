//! What a command needs that a test calls from the desktop of its run. Outside of one there are only the windows of
//! the user, and nothing may be done to them.

use ferb::pointer::{Pointer, VARIABLE};
use windows::Win32::Foundation::{HANDLE, HWND, RECT};
use windows::Win32::System::StationsAndDesktops::{GetThreadDesktop, GetUserObjectInformationW, UOI_NAME};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetClassNameW, GetWindowRect, GetWindowTextW, IsWindowVisible,
};
use windows::core::{HSTRING, PCWSTR};

use crate::{Stop, report};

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

/// Prints a line for each window that is shown on this desktop: title, class, left, top, width, height.
pub fn list_windows() -> Result<(), Stop> {
    run_pointer()?;
    for window in report::shown() {
        let (mut title, mut class) = ([0u16; 512], [0u16; 256]);
        let mut place = RECT::default();
        unsafe {
            // Gone since it was listed.
            if GetWindowRect(window, &mut place).is_err() {
                continue;
            }
        }
        // Asks Windows, not the app, so that one which hangs does not hang this.
        let length = unsafe { GetWindowTextW(window, &mut title) }.max(0) as usize;
        let kind = unsafe { GetClassNameW(window, &mut class) }.max(0) as usize;
        println!(
            "{} {} {} {} {} {}",
            report::quoted(&String::from_utf16_lossy(&title[..length])),
            String::from_utf16_lossy(&class[..kind]),
            place.left,
            place.top,
            place.right - place.left,
            place.bottom - place.top,
        );
    }
    Ok(())
}
