//! `ferb mouse`: moves the pointer of this run, and tells a window of it as Windows would tell of a real mouse.

use std::thread::sleep;
use std::time::{Duration, Instant};

use ferb::pointer::{LEFT, Pointer, VARIABLE};
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONULL, MonitorFromPoint, ScreenToClient};
use windows::Win32::System::StationsAndDesktops::{GetThreadDesktop, GetUserObjectInformationW, UOI_NAME};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GUITHREADINFO, GetGUIThreadInfo, GetWindowThreadProcessId, PostMessageW, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEMOVE, WindowFromPoint,
};
use windows::core::BOOL;

use crate::Stop;

/// One step of a move.
const STEP: Duration = Duration::from_millis(10);

#[derive(Debug, PartialEq)]
pub enum Action {
    /// To a place on the screen. A mouse message cannot say more than 16 bits for each side.
    Move {
        to: (i16, i16),
        time: Duration,
    },
    /// And how long to wait for the turn.
    Down {
        wait: Duration,
    },
    Up,
}

/// Success means that the messages were sent, not that the app has acted on them.
pub fn run(action: &Action) -> Result<(), Stop> {
    let pointer = of_this_run()?;
    // Places are real pixels, at any scale of the screen.
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    match *action {
        Action::Move { to, time } => {
            let to = (to.0.into(), to.1.into());
            on_a_screen(to)?;
            Ok(glide(&pointer, to, time)?)
        }
        Action::Down { wait } => {
            take_turn(&pointer, wait)?;
            let Some(window) = target(pointer.at()) else {
                pointer.end_turn();
                return Err("there is no window under the pointer".into());
            };
            pointer.hold(LEFT);
            Ok(post(window, WM_LBUTTONDOWN, &pointer)?)
        }
        Action::Up => {
            pointer.hold(0);
            // Let go over nothing, nobody is told.
            let told = target(pointer.at()).map_or(Ok(()), |window| post(window, WM_LBUTTONUP, &pointer));
            pointer.end_turn();
            Ok(told?)
        }
    }
}

fn take_turn(pointer: &Pointer, wait: Duration) -> Result<(), Stop> {
    let end = Instant::now() + wait;
    pointer.ask_turn();
    while !pointer.has_turn() {
        if Instant::now() > end {
            pointer.end_turn();
            return Err(Stop::not_counted("another run still has a button down"));
        }
        sleep(Duration::from_millis(2));
    }
    Ok(())
}

/// The pointer of the run this process is in. Outside of one there is only the mouse of the user, and their windows.
fn of_this_run() -> Result<Pointer, String> {
    let refused = || "the mouse can only be used inside `ferb run`".to_owned();
    let name = std::env::var(VARIABLE).map_err(|_| refused())?;
    // The variable can leak to a process on the desktop of the user, and nothing may be sent to their windows.
    if desktop_name().map_err(|error| error.message())? != name {
        return Err(refused());
    }
    Pointer::open(&name).map_err(|error| format!("cannot reach the pointer of this run: {}", error.message()))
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

/// A hand could not put the pointer anywhere else, and Windows garbles such a place for an app that it scales.
fn on_a_screen((x, y): (i32, i32)) -> Result<(), String> {
    let monitor = unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONULL) };
    if monitor.is_invalid() {
        return Err(format!("{x} {y} is on no screen"));
    }
    Ok(())
}

/// Moves in small steps, so that the app sees the pointer on its way, as it would with a hand on the mouse.
fn glide(pointer: &Pointer, to: (i32, i32), time: Duration) -> Result<(), String> {
    let from = pointer.at();
    let steps = u32::try_from(time.as_millis() / STEP.as_millis())
        .unwrap_or(u32::MAX)
        .max(1);
    let start = Instant::now();
    for step in 1..=steps {
        sleep((start + time * step / steps).saturating_duration_since(Instant::now()));
        let part =
            |from: i32, to: i32| from + (i64::from(to - from) * i64::from(step) / i64::from(steps)) as i32;
        pointer.put((part(from.0, to.0), part(from.1, to.1)));
        if let Some(window) = target(pointer.at()) {
            post(window, WM_MOUSEMOVE, pointer)?;
        }
    }
    Ok(())
}

/// The window that a real mouse would tell: the one that has taken it, or else the one under the pointer.
fn target((x, y): (i32, i32)) -> Option<HWND> {
    captured().or_else(|| {
        let window = unsafe { WindowFromPoint(POINT { x, y }) };
        (!window.is_invalid()).then_some(window)
    })
}

/// The window that has taken the mouse. Each thread has its own, so the thread of every window here is asked.
fn captured() -> Option<HWND> {
    unsafe extern "system" fn ask(window: HWND, found: LPARAM) -> BOOL {
        let mut thread = GUITHREADINFO {
            cbSize: size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        let id = unsafe { GetWindowThreadProcessId(window, None) };
        if unsafe { GetGUIThreadInfo(id, &mut thread) }.is_ok() && !thread.hwndCapture.is_invalid() {
            unsafe { *(found.0 as *mut HWND) = thread.hwndCapture };
            return false.into();
        }
        true.into()
    }
    let mut found = HWND::default();
    // It reports an error also when the search was cut short, so the result says nothing.
    let _ = unsafe { EnumWindows(Some(ask), LPARAM((&raw mut found) as isize)) };
    (!found.is_invalid()).then_some(found)
}

fn post(window: HWND, message: u32, pointer: &Pointer) -> Result<(), String> {
    let (x, y) = pointer.at();
    let mut at = POINT { x, y };
    let _ = unsafe { ScreenToClient(window, &mut at) };
    let place = u32::from(at.x as u16) | u32::from(at.y as u16) << 16;
    let held = WPARAM(pointer.held() as usize);
    unsafe { PostMessageW(Some(window), message, held, LPARAM(place as isize)) }
        .map_err(|error| format!("the window did not take the message: {}", error.message()))
}
