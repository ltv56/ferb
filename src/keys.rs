//! `ferb type` and `ferb key`: keys for the app of a run. The keyboard of the user is not touched: the keys are posted
//! as messages to the window that would have them.

use std::thread::sleep;
use std::time::{Duration, Instant};

use ferb::pointer::Pointer;
use windows::Win32::Foundation::{ERROR_NOT_ENOUGH_QUOTA, HWND, LPARAM, WPARAM};
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyboardState, MAPVK_VK_TO_VSC, MapVirtualKeyW, SetKeyboardState, VIRTUAL_KEY, VK_BACK, VK_CONTROL,
    VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE, VK_F1, VK_HOME, VK_INSERT, VK_LCONTROL, VK_LEFT, VK_LMENU,
    VK_LSHIFT, VK_MENU, VK_NEXT, VK_PRIOR, VK_RETURN, VK_RIGHT, VK_SHIFT, VK_SPACE, VK_TAB, VK_UP,
    VkKeyScanW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GA_ROOTOWNER, GUITHREADINFO, GetAncestor, GetGUIThreadInfo, GetWindowThreadProcessId, IsWindow, MSG,
    PM_NOREMOVE, PeekMessageW, PostMessageW, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_CHAR, WM_KEYDOWN,
    WM_KEYUP, WM_NULL, WM_SYSKEYDOWN, WM_SYSKEYUP,
};

use crate::{Stop, inside};

/// For the app to take a key before it is let go. There is no way to ask it whether it has.
const SETTLE: Duration = Duration::from_millis(50);
const ANSWER: Duration = Duration::from_secs(10);

/// A key with what is held down with it.
pub struct Combo {
    ctrl: bool,
    shift: bool,
    alt: bool,
    key: VIRTUAL_KEY,
    /// One of the keys that are apart from the letters and the number pad.
    extended: bool,
}

/// Reads `enter`, `ctrl+s`, `ctrl+shift+f5`. The key of the Windows logo is not taken, as it speaks to Windows and
/// not to the app.
pub fn combo(words: &str) -> Result<Combo, String> {
    let wrong =
        || format!("{words:?} is no key: give ctrl, shift or alt, then a key, such as ctrl+s or enter");
    let mut parts: Vec<&str> = words.split('+').collect();
    let name = parts.pop().ok_or_else(wrong)?;
    let mut combo = Combo {
        ctrl: false,
        shift: false,
        alt: false,
        key: VIRTUAL_KEY(0),
        extended: false,
    };
    for held in parts {
        match held.to_ascii_lowercase().as_str() {
            "ctrl" => combo.ctrl = true,
            "shift" => combo.shift = true,
            "alt" => combo.alt = true,
            _ => return Err(wrong()),
        }
    }
    let lower = name.to_ascii_lowercase();
    let named = match lower.as_str() {
        "enter" => Some((VK_RETURN, false)),
        "esc" => Some((VK_ESCAPE, false)),
        "tab" => Some((VK_TAB, false)),
        "space" => Some((VK_SPACE, false)),
        "backspace" => Some((VK_BACK, false)),
        "delete" => Some((VK_DELETE, true)),
        "insert" => Some((VK_INSERT, true)),
        "home" => Some((VK_HOME, true)),
        "end" => Some((VK_END, true)),
        "pageup" => Some((VK_PRIOR, true)),
        "pagedown" => Some((VK_NEXT, true)),
        "up" => Some((VK_UP, true)),
        "down" => Some((VK_DOWN, true)),
        "left" => Some((VK_LEFT, true)),
        "right" => Some((VK_RIGHT, true)),
        _ => lower
            .strip_prefix('f')
            .and_then(|number| number.parse::<u16>().ok())
            .filter(|number| (1..=24).contains(number))
            .map(|number| (VIRTUAL_KEY(VK_F1.0 + number - 1), false)),
    };
    if let Some((key, extended)) = named {
        (combo.key, combo.extended) = (key, extended);
        return Ok(combo);
    }
    let mut letters = name.chars();
    let (Some(letter), None) = (letters.next(), letters.next()) else {
        return Err(wrong());
    };
    if letter.is_ascii_alphanumeric() {
        combo.key = VIRTUAL_KEY(letter.to_ascii_uppercase() as u16);
        return Ok(combo);
    }
    // Which key makes this sign, and with what held, depends on the layout of the keyboard.
    let unit = u16::try_from(u32::from(letter)).map_err(|_| wrong())?;
    let scan = unsafe { VkKeyScanW(unit) };
    if scan == -1 {
        return Err(wrong());
    }
    combo.key = VIRTUAL_KEY(scan as u16 & 0xff);
    combo.shift |= scan & 0x100 != 0;
    combo.ctrl |= scan & 0x200 != 0;
    combo.alt |= scan & 0x400 != 0;
    Ok(combo)
}

/// Where the keys of this window go: what has the focus in it, or in a dialog of it, or else the window itself.
fn focus(name: &str) -> Result<HWND, Stop> {
    let window = inside::window(name).ok_or_else(|| Stop::failed(format!("there is no window {name:?}")))?;
    let mut thread = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    let id = unsafe { GetWindowThreadProcessId(window, None) };
    let known = unsafe { GetGUIThreadInfo(id, &mut thread) }.is_ok();
    let focus = thread.hwndFocus;
    let its_own = known && !focus.is_invalid() && unsafe { GetAncestor(focus, GA_ROOTOWNER) } == window;
    Ok(if its_own { focus } else { window })
}

/// Posts, waiting while the queue of the app is full.
fn post(window: HWND, message: u32, wparam: usize, lparam: isize) -> Result<(), Stop> {
    let by = Instant::now() + ANSWER;
    loop {
        let posted = unsafe { PostMessageW(Some(window), message, WPARAM(wparam), LPARAM(lparam)) };
        let Err(error) = posted else {
            return Ok(());
        };
        if error.code() != ERROR_NOT_ENOUGH_QUOTA.to_hresult() {
            return Err(Stop::not_counted(format!(
                "cannot reach the window: {}",
                error.message()
            )));
        }
        if Instant::now() > by {
            return Err(Stop::not_counted("the app does not take what is typed"));
        }
        sleep(SETTLE);
    }
}

pub fn type_text(window: &str, text: &str) -> Result<(), Stop> {
    inside::run_pointer()?;
    let target = focus(window)?;
    // A new line is what the Enter key types.
    for unit in text.replace("\r\n", "\n").replace('\n', "\r").encode_utf16() {
        post(target, WM_CHAR, unit.into(), 1)?;
    }
    Ok(())
}

/// Shares the keyboard state of the thread of a window, so that what is set here is what it sees as held down.
struct Shared {
    mine: u32,
    theirs: u32,
    state: [u8; 256],
}

impl Shared {
    fn with(window: HWND) -> Result<Self, Stop> {
        let mine = unsafe { GetCurrentThreadId() };
        let theirs = unsafe { GetWindowThreadProcessId(window, None) };
        let mut message = MSG::default();
        // Only a thread with a queue of messages can share one.
        let _ = unsafe { PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE) };
        if !unsafe { AttachThreadInput(mine, theirs, true) }.as_bool() {
            return Err(Stop::not_counted("cannot reach the keyboard state of the app"));
        }
        let mut shared = Self {
            mine,
            theirs,
            state: [0; 256],
        };
        unsafe { GetKeyboardState(&mut shared.state) }.map_err(|error| error.message())?;
        Ok(shared)
    }

    /// These keys are down, and no other.
    fn hold(&self, keys: &[VIRTUAL_KEY]) -> Result<(), Stop> {
        // The low bit of each says whether a key like Caps Lock is on.
        let mut state = self.state.map(|key| key & 1);
        for key in keys {
            state[usize::from(key.0)] |= 0x80;
        }
        Ok(unsafe { SetKeyboardState(&state) }.map_err(|error| error.message())?)
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        let _ = self.hold(&[]);
        let _ = unsafe { AttachThreadInput(self.mine, self.theirs, false) };
    }
}

fn message(combo: &Combo, key: VIRTUAL_KEY, up: bool) -> (u32, isize) {
    let system = combo.alt && !combo.ctrl;
    let kind = match (system, up) {
        (false, false) => WM_KEYDOWN,
        (false, true) => WM_KEYUP,
        (true, false) => WM_SYSKEYDOWN,
        (true, true) => WM_SYSKEYUP,
    };
    let scan = unsafe { MapVirtualKeyW(key.0.into(), MAPVK_VK_TO_VSC) };
    let mut detail = 1 | (scan as isize) << 16;
    if combo.extended && key == combo.key {
        detail |= 1 << 24;
    }
    if system {
        detail |= 1 << 29;
    }
    if up {
        detail |= 0xc000_0000;
    }
    (kind, detail)
}

/// Lets the app of the run see these keys as down to those who ask for them one by one.
fn show(pointer: &Pointer, keys: &[VIRTUAL_KEY], down: bool) {
    keys.iter().for_each(|key| pointer.press(key.0, down));
}

pub fn press(window: &str, combo: &Combo) -> Result<(), Stop> {
    let pointer = inside::run_pointer()?;
    let target = focus(window)?;
    // What is held first, with both names it goes by, and the key itself last.
    let holds = [
        (combo.ctrl, VK_CONTROL, VK_LCONTROL),
        (combo.shift, VK_SHIFT, VK_LSHIFT),
        (combo.alt, VK_MENU, VK_LMENU),
    ];
    let holds: Vec<_> = holds.into_iter().filter(|(held, ..)| *held).collect();
    let mut down: Vec<VIRTUAL_KEY> = holds.iter().flat_map(|(_, any, left)| [*any, *left]).collect();
    down.push(combo.key);
    let tapped: Vec<VIRTUAL_KEY> = holds.iter().map(|(_, any, _)| *any).chain([combo.key]).collect();
    let shared = Shared::with(target)?;
    shared.hold(&down)?;
    show(&pointer, &down, true);
    let sent = || -> Result<(), Stop> {
        for up in [false, true] {
            let mut order = tapped.clone();
            if up {
                order.reverse();
            }
            for key in order {
                let (kind, detail) = message(combo, key, up);
                post(target, kind, key.0.into(), detail)?;
            }
        }
        sleep(SETTLE);
        // Answers once it is taking messages again.
        let answered = unsafe {
            let time = ANSWER.as_millis() as u32;
            SendMessageTimeoutW(
                target,
                WM_NULL,
                WPARAM(0),
                LPARAM(0),
                SMTO_ABORTIFHUNG,
                time,
                None,
            )
        };
        sleep(SETTLE);
        // A key may close the window. Then it was taken, and there is nobody left to answer.
        if answered.0 == 0 && unsafe { IsWindow(Some(target)) }.as_bool() {
            return Err(Stop::not_counted("the app does not answer"));
        }
        Ok(())
    };
    let sent = sent();
    show(&pointer, &down, false);
    drop(shared);
    sent
}
