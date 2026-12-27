//! `ferb mouse`: moves the pointer of this run, and tells a window of it as Windows would tell of a real mouse.

use std::thread::sleep;
use std::time::{Duration, Instant};

use ferb::pointer::{LEFT, Pointer};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONULL, MonitorFromPoint, ScreenToClient};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GUITHREADINFO, GetClassNameW, GetGUIThreadInfo, GetWindowThreadProcessId, HTCLIENT,
    IsWindow, PostMessageW, SMTO_ABORTIFHUNG, SMTO_NORMAL, SendMessageTimeoutW, WHEEL_DELTA, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEHWHEEL, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCHITTEST, WM_NCLBUTTONDOWN,
    WM_NCLBUTTONUP, WM_NCMOUSEMOVE, WM_NULL, WindowFromPoint,
};
use windows::core::BOOL;

use crate::{Stop, inside};

/// One step of a move.
/// How long `up` waits for a drag to end.
const DRAG_WAIT: Duration = Duration::from_secs(10);
/// How long a window has to say where on it the pointer is.
const ANSWER: Duration = Duration::from_secs(10);
const WM_MOUSELEAVE: u32 = 0x02A3;
const WM_NCMOUSELEAVE: u32 = 0x02A2;
const SETTLE: Duration = Duration::from_millis(20);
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
    /// Notches of the wheel, away from the hand if above zero. Across: of the wheel that tilts.
    Wheel {
        notches: i16,
        across: bool,
    },
}

/// Success means that the messages were sent, not that the app has acted on them.
pub fn run(action: &Action) -> Result<(), Stop> {
    let pointer = inside::run_pointer()?;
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
            let told = post(window, WM_LBUTTONDOWN, &pointer);
            if told.is_err() {
                // The window never heard of it, so no button is down.
                pointer.hold(0);
                pointer.end_turn();
            } else {
                wait_until_taken(window);
            }
            told
        }
        Action::Up => {
            // Asked before the button goes up, as OLE may be quick to let go.
            let dragging = dragging();
            pointer.hold(0);
            // Let go over nothing, nobody is told.
            let told = target(pointer.at()).map_or(Ok(()), |window| post(window, WM_LBUTTONUP, &pointer));
            // An app that does not answer takes the news later. Until it has, a move would change where a dragged
            // thing lands, and no other run could start a drag.
            if dragging && !drag_ends_within(DRAG_WAIT, pointer.at()) {
                return Err(Stop::not_counted(
                    "the drag goes on: an app under it does not answer",
                ));
            }
            pointer.end_turn();
            Ok(told?)
        }
        Action::Wheel { notches, across } => {
            let at = pointer.at();
            let window = target(at).ok_or("there is no window under the pointer")?;
            let message = if across { WM_MOUSEHWHEEL } else { WM_MOUSEWHEEL };
            // Unlike the other mouse messages, the wheel says where it is on the screen, not in the window.
            let delta = i32::from(notches) * WHEEL_DELTA as i32;
            let turned = (delta as u32 & 0xffff) << 16 | pointer.held();
            let place = (at.1 as u32 & 0xffff) << 16 | (at.0 as u32 & 0xffff);
            let to = (WPARAM(turned as usize), LPARAM(place as isize));
            unsafe { PostMessageW(Some(window), message, to.0, to.1) }.map_err(|error| error.message())?;
            Ok(())
        }
    }
}

/// A test goes on as soon as `down` is back. An app that starts a drag on the press has to get that far first, or
/// the next move goes to whatever is under the pointer and the drag never hears of it. Asked twice: the first answer
/// may come before the app has taken the press. By the second it has, or its drag has begun and takes messages.
fn wait_until_taken(window: HWND) {
    let time = ANSWER.as_millis() as u32;
    for _ in 0..2 {
        let (none, zero) = (WPARAM(0), LPARAM(0));
        unsafe { SendMessageTimeoutW(window, WM_NULL, none, zero, SMTO_ABORTIFHUNG, time, None) };
        sleep(SETTLE);
    }
}

/// OLE holds the mouse with a window of its own for as long as a drag goes on.
fn dragging() -> bool {
    captured().is_some_and(|window| {
        let mut name = [0u16; 32];
        let length = unsafe { GetClassNameW(window, &mut name) };
        String::from_utf16_lossy(&name[..length as usize]) == "CLIPBRDWNDCLASS"
    })
}

/// OLE lets go of the mouse before the app under the pointer has taken what was dropped, so that one is asked too:
/// it answers once it is done.
fn drag_ends_within(wait: Duration, (x, y): (i32, i32)) -> bool {
    let end = Instant::now() + wait;
    while dragging() {
        if Instant::now() > end {
            return false;
        }
        sleep(Duration::from_millis(2));
    }
    // A moment for OLE to tell the app, and after its answer one for the drag to return.
    sleep(SETTLE);
    let window = unsafe { WindowFromPoint(POINT { x, y }) };
    if !window.is_invalid() {
        let left = end.saturating_duration_since(Instant::now()).as_millis() as u32;
        let (none, zero) = (WPARAM(0), LPARAM(0));
        let answer =
            unsafe { SendMessageTimeoutW(window, WM_NULL, none, zero, SMTO_NORMAL, left.max(1), None) };
        if answer.0 == 0 {
            return false;
        }
        sleep(SETTLE);
    }
    true
}

pub fn take_turn(pointer: &Pointer, wait: Duration) -> Result<(), Stop> {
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

/// A hand could not put the pointer anywhere else, and Windows garbles such a place for an app that it scales.
pub fn on_a_screen((x, y): (i32, i32)) -> Result<(), String> {
    let monitor = unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONULL) };
    if monitor.is_invalid() {
        return Err(format!("{x} {y} is on no screen"));
    }
    Ok(())
}

/// Moves in small steps, so that the app sees the pointer on its way, as it would with a hand on the mouse.
pub fn glide(pointer: &Pointer, to: (i32, i32), time: Duration) -> Result<(), Stop> {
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
        match target(pointer.at()) {
            Some(window) => post(window, WM_MOUSEMOVE, pointer)?,
            None => leave_for(pointer, None),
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

pub fn post(window: HWND, message: u32, pointer: &Pointer) -> Result<(), Stop> {
    let (x, y) = pointer.at();
    // A window that has taken the mouse is not asked where the pointer is: all it gets is as for its client area.
    let taken = captured().is_some();
    let part = if taken {
        None
    } else {
        part_outside_client(window, (x, y))?
    };
    if !taken {
        leave_for(pointer, Some((window, part.is_some())));
    }
    let (message, wparam, place) = match part {
        // On a title bar, a border or a scroll bar, the message names the part, and the place is on the screen.
        Some(part) => {
            let message = match message {
                WM_LBUTTONDOWN => WM_NCLBUTTONDOWN,
                WM_LBUTTONUP => WM_NCLBUTTONUP,
                _ => WM_NCMOUSEMOVE,
            };
            (message, part, packed(x, y))
        }
        None => {
            let mut at = POINT { x, y };
            let _ = unsafe { ScreenToClient(window, &mut at) };
            (message, pointer.held() as usize, packed(at.x, at.y))
        }
    };
    unsafe { PostMessageW(Some(window), message, WPARAM(wparam), place) }
        .map_err(|error| format!("the window did not take the message: {}", error.message()))?;
    Ok(())
}

/// Two places of 16 bits each, as a mouse message carries them.
fn packed(x: i32, y: i32) -> LPARAM {
    LPARAM((u32::from(x as u16) | u32::from(y as u16) << 16) as isize)
}

/// Tells the window that the pointer was on before that it has left, as Windows does for a window that asks. Here
/// Windows cannot: with no cursor on the desktop of a run, it would say so at once.
fn leave_for(pointer: &Pointer, now: Option<(HWND, bool)>) {
    // Windows uses 32 bits of a window handle.
    let now = now.map(|(window, outside)| (window.0 as usize as u32, outside));
    let before = pointer.over();
    if before == now {
        return;
    }
    if let Some((window, outside)) = before {
        let window = HWND(window as i32 as isize as *mut _);
        let message = if outside { WM_NCMOUSELEAVE } else { WM_MOUSELEAVE };
        // The window may be gone.
        let _ = unsafe { PostMessageW(Some(window), message, WPARAM(0), LPARAM(0)) };
    }
    pointer.set_over(now);
}

/// The part of the window outside its client area that the pointer is on, as the window says when asked. Without an
/// answer there is no telling which message is due.
fn part_outside_client(window: HWND, (x, y): (i32, i32)) -> Result<Option<usize>, Stop> {
    let mut part = 0;
    let (none, place) = (WPARAM(0), packed(x, y));
    let answered = unsafe {
        let into = Some(&raw mut part);
        let time = ANSWER.as_millis() as u32;
        SendMessageTimeoutW(window, WM_NCHITTEST, none, place, SMTO_ABORTIFHUNG, time, into)
    };
    if answered.0 == 0 && unsafe { IsWindow(Some(window)) }.as_bool() {
        return Err(Stop::not_counted("the app does not answer"));
    }
    // "Nowhere", "see through me" and errors are zero or below.
    Ok((part as isize > HTCLIENT as isize).then_some(part))
}
