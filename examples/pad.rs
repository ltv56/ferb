//! A window that says what the mouse does to it, and `pad drive` and `pad scaled`, test scripts that move the
//! mouse over it. `pad drive-titled` is the same over a window that draws its own title bar.
use std::cell::Cell;
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio, exit};
use std::thread::sleep;
use std::time::Duration;

use ferb::pointer::{Pointer, VARIABLE};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateSolidBrush, DeleteObject, EndPaint, EnumDisplayMonitors, FillRect, HDC, HMONITOR,
    InvalidateRect, PAINTSTRUCT, ScreenToClient,
};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForMonitor, MDT_EFFECTIVE_DPI,
    SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyState, MOD_ALT, MOD_CONTROL, MOD_SHIFT, RegisterHotKey, ReleaseCapture,
    SetCapture, TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT, TRACKMOUSEEVENT_FLAGS, TrackMouseEvent,
    UnregisterHotKey, VK_F24, VK_LBUTTON,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, FindWindowW, GetCursorPos, GetMessageW,
    GetPhysicalCursorPos, GetWindowRect, HTCAPTION, HTCLIENT, HTCLOSE, MSG, RegisterClassW, SWP_NOACTIVATE,
    SWP_NOSIZE, SWP_NOZORDER, SetWindowPos, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEHWHEEL, WM_MOUSEMOVE,
    WM_MOUSEWHEEL, WM_NCHITTEST, WM_NCLBUTTONDOWN, WM_NCLBUTTONUP, WM_NCMOUSEMOVE, WM_PAINT, WNDCLASSW,
    WNDPROC, WS_EX_TOPMOST, WS_POPUP, WS_VISIBLE,
};
use windows::core::{BOOL, w};

/// Where the window is on the screen, and how large.
const AT: (i32, i32) = (50, 50);
const SIZE: (i32, i32) = (300, 200);

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.split_first() {
        Some((mode, commands)) if mode == "drive" => drive(&[], commands),
        Some((mode, commands)) if mode == "drive-titled" => drive(&["titled"], commands),
        Some((mode, _)) if mode == "scaled" => scaled(),
        Some((mode, commands)) if mode == "script" => script(commands),
        Some((mode, held)) if mode == "hotkey" => hotkey(&held[0]),
        mode => {
            let own = ferb::use_test_pointer().unwrap();
            // By hand it would open on the desktop of the user, and stay there.
            if !own {
                eprintln!("only inside `ferb run`");
                exit(2);
            }
            println!("pointer of its own: {own}");
            if mode.is_some_and(|(mode, _)| mode == "unaware") {
                // Windows scales its pixels for it on a scaled monitor.
                show(Some(compare));
            } else {
                be_aware();
                if std::env::var_os("PAD_BUSY").is_some() {
                    std::thread::spawn(|| {
                        loop {
                            std::hint::spin_loop();
                        }
                    });
                }
                TITLED.set(mode.is_some_and(|(mode, _)| mode == "titled"));
                show(Some(feel));
            }
        }
    }
}

/// Takes a hotkey as an app would, and keeps it until the file it writes is gone.
fn hotkey(held: &str) {
    assert!(ferb::use_test_pointer().unwrap(), "only inside `ferb run`");
    // No keyboard has F24, so this is nobody's.
    let keys = MOD_CONTROL | MOD_ALT | MOD_SHIFT;
    let taken = unsafe { RegisterHotKey(None, 1, keys, VK_F24.0.into()) };
    println!("the app has its hotkey: {}", taken.is_ok());
    std::fs::write(held, "").unwrap();
    for _ in 0..1000 {
        if !std::path::Path::new(held).exists() {
            break;
        }
        sleep(Duration::from_millis(10));
    }
    let _ = unsafe { UnregisterHotKey(None, 1) };
}

/// Speaks in real pixels from here on, like the tool.
fn be_aware() {
    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) }.unwrap();
}

/// Starts a pad, and reads what it says.
fn start(args: &[&str]) -> impl Iterator<Item = String> {
    let pad = Command::new(std::env::current_exe().unwrap())
        .args(args)
        .stdout(Stdio::piped())
        .spawn();
    BufReader::new(pad.unwrap().stdout.take().unwrap())
        .lines()
        .map(Result::unwrap)
}

fn mouse(words: &[&str]) {
    let words = words
        .iter()
        .map(|&word| if word == "away" { "move" } else { word });
    let status = Command::new(std::env::var("FERB").unwrap())
        .arg("mouse")
        .args(words)
        .status()
        .unwrap();
    if !status.success() {
        exit(status.code().unwrap());
    }
}

/// Gives the mouse these commands one by one, each after the window has said that it felt the last one.
fn drive(pad: &[&str], commands: &[String]) {
    let mut said = start(pad);
    println!("{}\n{}", said.next().unwrap(), said.next().unwrap());
    for command in commands {
        // Stays as it is, so that a test can kill the run in the middle of a press.
        if command == "sleep" {
            sleep(Duration::from_secs(60));
            continue;
        }
        let words: Vec<&str> = command.split(' ').collect();
        mouse(&words);
        // Off the pad, so it has nothing to say.
        if words[0] == "away" {
            continue;
        }
        let felt = match words[..] {
            ["move", x, y, ..] => {
                let [x, y] = [x, y].map(|side| side.parse::<i32>().unwrap());
                format!("move {} {}", x - AT.0, y - AT.1)
            }
            _ => words[0].to_owned(),
        };
        println!("{}", said.find(|line| line.starts_with(&felt)).unwrap());
    }
}

/// Runs these commands of the tool on the pad, one after the other. The words of each are parted by `|`. After
/// `may|` the script goes on when the tool fails, and `held` says which buttons the run holds down.
fn script(commands: &[String]) {
    let mut said = start(&[]).skip(1);
    said.next().unwrap();
    for command in commands {
        if command == "held" {
            let page = std::env::var(VARIABLE).unwrap();
            println!("held {}", Pointer::open(&page).unwrap().held());
            continue;
        }
        let (may, command) = match command.strip_prefix("may|") {
            Some(command) => (true, command),
            None => (false, command.as_str()),
        };
        let tool = std::env::var("FERB").unwrap();
        let status = Command::new(tool).args(command.split('|')).status().unwrap();
        if may {
            println!("exit {}", status.code().unwrap());
        } else if !status.success() {
            exit(status.code().unwrap());
        }
    }
}

/// Puts a pad that is not DPI aware on a scaled monitor, and the pointer into its middle.
fn scaled() {
    be_aware();
    let Some(monitor) = scaled_monitor() else {
        eprintln!("no monitor is scaled above 100%");
        exit(77);
    };
    // Its first two lines say that it is there.
    let mut said = start(&["unaware"]).skip(2);
    let mut place = RECT::default();
    unsafe {
        while FindWindowW(w!("ferb-pad"), None).is_err() {
            sleep(Duration::from_millis(10));
        }
        let window = FindWindowW(w!("ferb-pad"), None).unwrap();
        let (x, y) = (monitor.left + 100, monitor.top + 100);
        SetWindowPos(
            window,
            None,
            x,
            y,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        )
        .unwrap();
        GetWindowRect(window, &mut place).unwrap();
    }
    let middle =
        [(place.left + place.right) / 2, (place.top + place.bottom) / 2].map(|side| side.to_string());
    mouse(&["move", &middle[0], &middle[1], "0"]);
    println!("{}", said.next().unwrap());
}

fn scaled_monitor() -> Option<RECT> {
    unsafe extern "system" fn look(monitor: HMONITOR, _: HDC, place: *mut RECT, found: LPARAM) -> BOOL {
        let (mut across, mut down) = (0, 0);
        let known = unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut across, &mut down) };
        if known.is_ok() && across > 96 {
            unsafe { *(found.0 as *mut Option<RECT>) = Some(*place) };
            return false.into();
        }
        true.into()
    }
    let mut found: Option<RECT> = None;
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(look), LPARAM((&raw mut found) as isize)) };
    found
}

/// For the pad that Windows scales: the place in the window that the message gives, and the one it gets by asking.
extern "system" fn compare(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if message != WM_MOUSEMOVE {
        return unsafe { DefWindowProcW(window, message, wparam, lparam) };
    }
    let mut asked = POINT::default();
    unsafe {
        GetCursorPos(&mut asked).unwrap();
        let _ = ScreenToClient(window, &mut asked);
    }
    let (x, y) = (lparam.0 as i16, (lparam.0 >> 16) as i16);
    println!("{x} {y} {} {}", asked.x, asked.y);
    LRESULT(0)
}

/// With a title bar that it draws itself: this high, with one button this wide at its right end.
const BAR: i32 = 30;
const BUTTON: i32 = 40;

const WM_NCMOUSELEAVE: u32 = 0x02A2;
const WM_MOUSELEAVE: u32 = 0x02A3;

thread_local!(static TITLED: Cell<bool> = const { Cell::new(false) });
// How often it was told that the pointer has left the bar, or the part below.
thread_local!(static GONE: Cell<u32> = const { Cell::new(0) });

/// As an app does that lights up what the pointer is on: it asks to be told when the pointer goes.
fn watch(window: HWND, part: TRACKMOUSEEVENT_FLAGS) {
    let mut track = TRACKMOUSEEVENT {
        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
        dwFlags: TME_LEAVE | part,
        hwndTrack: window,
        dwHoverTime: 0,
    };
    unsafe { TrackMouseEvent(&mut track) }.unwrap();
}

/// What a titled pad hears besides: of its bar, and of the pointer going. The mouse says on the bar which part it
/// is on, and where that is on the screen.
fn feel_bar(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
    let mut at = POINT {
        x: (lparam.0 as i16).into(),
        y: ((lparam.0 >> 16) as i16).into(),
    };
    if message == WM_NCMOUSELEAVE || message == WM_MOUSELEAVE {
        GONE.set(GONE.get() + 1);
        return Some(LRESULT(0));
    }
    if message == WM_MOUSEMOVE {
        watch(window, TRACKMOUSEEVENT_FLAGS(0));
    }
    if !matches!(
        message,
        WM_NCHITTEST | WM_NCMOUSEMOVE | WM_NCLBUTTONDOWN | WM_NCLBUTTONUP
    ) {
        return None;
    }
    let _ = unsafe { ScreenToClient(window, &mut at) };
    let name = match message {
        WM_NCMOUSEMOVE => {
            watch(window, TME_NONCLIENT);
            "move"
        }
        WM_NCLBUTTONDOWN => "down",
        WM_NCLBUTTONUP => "up",
        _ => {
            let part = match at {
                POINT { y: BAR.., .. } => HTCLIENT,
                POINT { x, .. } if x >= SIZE.0 - BUTTON => HTCLOSE,
                _ => HTCAPTION,
            };
            return Some(LRESULT(part as isize));
        }
    };
    let (x, y, part, gone) = (at.x, at.y, wparam.0, GONE.get());
    println!("{name} {x} {y} | on {part} | gone {gone}");
    Some(LRESULT(0))
}

thread_local!(static MOVES: Cell<u32> = const { Cell::new(0) });
thread_local!(static COLOR: Cell<u32> = const { Cell::new(GREEN) });
/// As Windows writes colours: 0x00BBGGRR.
const GREEN: u32 = 0x0000_8000;
const RED: u32 = 0x0000_00ff;

/// With `PAD_KEEPS=always` it holds on to one more MB at each release, as a leak does; with a number, only that many
/// times, as a cache does; with `after:` and a number, only once that many have passed.
fn keep() {
    thread_local!(static RELEASES: Cell<u32> = const { Cell::new(0) });
    let Ok(keeps) = std::env::var("PAD_KEEPS") else {
        return;
    };
    let before = RELEASES.get();
    RELEASES.set(before + 1);
    let now = match keeps.strip_prefix("after:") {
        Some(start) => before >= start.parse().unwrap(),
        None => keeps.parse().map_or(true, |limit: u32| before < limit),
    };
    if now {
        std::mem::forget(std::hint::black_box(vec![1u8; 1 << 20]));
    }
}

fn turn(window: HWND, color: u32) {
    COLOR.set(color);
    let _ = unsafe { InvalidateRect(Some(window), None, false) };
}

fn paint(window: HWND) {
    let mut paint = PAINTSTRUCT::default();
    unsafe {
        let canvas = BeginPaint(window, &mut paint);
        let brush = CreateSolidBrush(COLORREF(COLOR.get()));
        FillRect(canvas, &paint.rcPaint, brush);
        let _ = DeleteObject(brush.into());
        let _ = EndPaint(window, &paint);
    }
}

extern "system" fn feel(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if TITLED.get()
        && let Some(answer) = feel_bar(window, message, wparam, lparam)
    {
        return answer;
    }
    let (x, y) = (lparam.0 as i16, (lparam.0 >> 16) as i16);
    let (mut cursor, mut physical) = (POINT::default(), POINT::default());
    // An app may ask either way, so both must answer the same.
    let seen = unsafe { GetCursorPos(&mut cursor) }.is_ok()
        && unsafe { GetPhysicalCursorPos(&mut physical) }.is_ok()
        && physical == cursor;
    let button = VK_LBUTTON.0.into();
    let held = unsafe { GetAsyncKeyState(button) < 0 && GetKeyState(button) < 0 };
    let asked = format!(
        "cursor {seen} {} {} held {held} keys {}",
        cursor.x, cursor.y, wparam.0
    );
    match message {
        // Turned by this much, at a place on the screen.
        WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
            let wheel = if message == WM_MOUSEWHEEL {
                "wheel"
            } else {
                "wheel across"
            };
            println!("{wheel} {} at {x} {y}", (wparam.0 >> 16) as i16);
        }
        WM_MOUSEMOVE => {
            let moves = MOVES.get() + 1;
            MOVES.set(moves);
            println!("move {x} {y} | {asked} | {moves} moves");
        }
        WM_PAINT => paint(window),
        WM_LBUTTONDOWN => {
            turn(window, RED);
            unsafe { SetCapture(window) };
            println!("down {x} {y} | {asked}");
        }
        WM_LBUTTONUP => {
            keep();
            turn(window, GREEN);
            unsafe { ReleaseCapture() }.unwrap();
            println!("up {x} {y} | {asked}");
        }
        _ => return unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
    LRESULT(0)
}

fn show(feel: WNDPROC) {
    let class = WNDCLASSW {
        lpfnWndProc: feel,
        lpszClassName: w!("ferb-pad"),
        ..Default::default()
    };
    unsafe {
        RegisterClassW(&class);
        let (style, (x, y), (width, height)) = (WS_POPUP | WS_VISIBLE, AT, SIZE);
        CreateWindowExW(
            WS_EX_TOPMOST,
            class.lpszClassName,
            w!(""),
            style,
            x,
            y,
            width,
            height,
            None,
            None,
            None,
            None,
        )
        .unwrap();
        println!("shown");
        // As an app that is stuck: it takes no message any more.
        if std::env::var_os("PAD_HANG").is_some() {
            sleep(Duration::from_secs(60));
        }
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            DispatchMessageW(&message);
        }
    }
}
