//! A window with a text box, a button and one shortcut, Ctrl+S, that says what keys and clicks do to it, and `keys
//! script`, which runs commands of the tool on such a window.
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio, exit};
use std::thread::sleep;
use std::time::Duration;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, SetFocus, VK_CONTROL, VK_ESCAPE, VK_MENU, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    ACCEL, CreateAcceleratorTableW, CreateWindowExW, DefWindowProcW, DispatchMessageW, ES_AUTOVSCROLL,
    ES_MULTILINE, FCONTROL, FVIRTKEY, FindWindowW, GetDlgItem, GetMessageW, GetWindowTextW, HMENU,
    LB_ADDSTRING, MSG, PostMessageW, RegisterClassW, SendMessageW, TranslateAcceleratorW, TranslateMessage,
    WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_CHAR, WM_COMMAND, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN,
    WM_SYSKEYUP, WNDCLASSW, WS_CHILD, WS_POPUP, WS_VISIBLE, WS_VSCROLL,
};
use windows::core::{HSTRING, PCWSTR, w};

const BOX: i32 = 1;
const BUTTON: u16 = 3;
const SAVE: u16 = 2;

/// Runs these commands of the tool on a window of its own, then prints what that one said, up to what is in its box.
/// The words of each command are parted by `|`.
fn script(mode: &str, commands: &[String]) {
    let mut app = Command::new(std::env::current_exe().unwrap());
    let mut app = app.arg(mode).stdout(Stdio::piped()).spawn().unwrap();
    let mut said = BufReader::new(app.stdout.take().unwrap())
        .lines()
        .map(Result::unwrap);
    assert_eq!(said.next().unwrap(), "shown");
    for command in commands {
        // `click|name` finds what has that name and clicks where the tool says it is.
        if let Some(name) = command.strip_prefix("click|") {
            let found = tool(&["find", "ferb-keys", name]);
            let (x, y) = found.lines().next().unwrap().split_once(' ').unwrap();
            tool(&["mouse", "move", x, y, "0"]);
            tool(&["mouse", "down"]);
            tool(&["mouse", "up"]);
        } else {
            print!("{}", tool(&command.split('|').collect::<Vec<_>>()));
        }
    }
    // Posted after all that the commands posted, so it is answered after them.
    sleep(Duration::from_millis(300));
    let Ok(window) = (unsafe { FindWindowW(w!("ferb-keys"), None) }) else {
        println!("closed");
        app.kill().unwrap();
        app.wait().unwrap();
        return;
    };
    unsafe { PostMessageW(Some(window), WM_APP, WPARAM(0), LPARAM(0)) }.unwrap();
    for line in said {
        println!("{line}");
        if line.starts_with("text ") {
            break;
        }
    }
    app.kill().unwrap();
    app.wait().unwrap();
}

/// Runs the tool, and ends with its exit code if it did not do it.
fn tool(args: &[&str]) -> String {
    let tool = std::env::var("FERB").unwrap();
    let done = Command::new(tool)
        .args(args)
        .stderr(Stdio::inherit())
        .output()
        .unwrap();
    if !done.status.success() {
        exit(done.status.code().unwrap());
    }
    String::from_utf8(done.stdout).unwrap()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // `plain` is an app that knows nothing of the tool.
    let own = match args.first().map(String::as_str) {
        Some("script") => return script("own", &args[1..]),
        Some("script-plain") => return script("plain", &args[1..]),
        mode => mode != Some("plain"),
    };
    if own {
        assert!(ferb::use_test_pointer().unwrap(), "only inside `ferb run`");
    }
    let class = WNDCLASSW {
        lpfnWndProc: Some(hear),
        lpszClassName: w!("ferb-keys"),
        ..Default::default()
    };
    unsafe {
        RegisterClassW(&class);
        let window = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class.lpszClassName,
            w!("ferb-keys"),
            WS_POPUP | WS_VISIBLE,
            400,
            50,
            300,
            200,
            None,
            None,
            None,
            None,
        )
        .unwrap();
        let style = WINDOW_STYLE((ES_MULTILINE | ES_AUTOVSCROLL) as u32) | WS_CHILD | WS_VISIBLE;
        let menu = Some(HMENU(BOX as usize as *mut _));
        let edit = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("EDIT"),
            None,
            style,
            0,
            0,
            300,
            160,
            Some(window),
            menu,
            None,
            None,
        )
        .unwrap();
        let button = |name: PCWSTR, x, style| {
            let menu = Some(HMENU(usize::from(BUTTON) as *mut _));
            let (kind, class) = (WINDOW_EX_STYLE(0), w!("BUTTON"));
            CreateWindowExW(
                kind,
                class,
                name,
                style,
                x,
                165,
                90,
                30,
                Some(window),
                menu,
                None,
                None,
            )
            .unwrap();
        };
        button(w!("Press me"), 10, WS_CHILD | WS_VISIBLE);
        button(w!("Twin"), 105, WS_CHILD | WS_VISIBLE);
        button(w!("Twin"), 200, WS_CHILD | WS_VISIBLE);
        button(w!("Not shown"), 10, WS_CHILD);
        // There, but beyond the edge of the window.
        button(w!("Out of view"), 1000, WS_CHILD | WS_VISIBLE);
        // A button below the edge of its parent, but inside the window: it is cut off and cannot be clicked.
        let (kind, class) = (WINDOW_EX_STYLE(0), w!("STATIC"));
        let holder = CreateWindowExW(
            kind,
            class,
            None,
            WS_CHILD | WS_VISIBLE,
            100,
            0,
            100,
            30,
            Some(window),
            None,
            None,
            None,
        )
        .unwrap();
        let (class, style) = (w!("BUTTON"), WS_CHILD | WS_VISIBLE);
        CreateWindowExW(
            kind,
            class,
            w!("Cut off"),
            style,
            0,
            60,
            90,
            30,
            Some(holder),
            None,
            None,
            None,
        )
        .unwrap();
        // A list that shows two of its rows. Where the others would be is still inside the window.
        let style = WS_CHILD | WS_VISIBLE | WS_VSCROLL;
        let (kind, class) = (WINDOW_EX_STYLE(0), w!("LISTBOX"));
        let list = CreateWindowExW(
            kind,
            class,
            None,
            style,
            200,
            0,
            100,
            36,
            Some(window),
            None,
            None,
            None,
        )
        .unwrap();
        for row in 0..30 {
            let name = HSTRING::from(format!("row {row}"));
            SendMessageW(list, LB_ADDSTRING, None, Some(LPARAM(name.as_ptr() as isize)));
        }
        let _ = SetFocus(Some(edit));
        let shortcuts = [ACCEL {
            fVirt: FCONTROL | FVIRTKEY,
            key: u16::from(b'S'),
            cmd: SAVE,
        }];
        let shortcuts = CreateAcceleratorTableW(&shortcuts).unwrap();
        println!("shown");
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            let name = match message.message {
                WM_KEYDOWN => "down",
                WM_KEYUP => "up",
                WM_SYSKEYDOWN => "sysdown",
                WM_SYSKEYUP => "sysup",
                WM_CHAR => "char",
                _ => "",
            };
            if !name.is_empty() {
                let held = [VK_CONTROL, VK_SHIFT, VK_MENU].map(|key| GetKeyState(key.0.into()) < 0);
                println!(
                    "{name} {} ctrl {} shift {} alt {}",
                    message.wParam.0, held[0], held[1], held[2]
                );
            }
            // As an app that quits on Esc: gone by the time the tool looks again.
            if message.message == WM_KEYDOWN && message.wParam.0 == usize::from(VK_ESCAPE.0) {
                std::process::exit(0);
            }
            if TranslateAcceleratorW(window, shortcuts, &message) != 0 {
                continue;
            }
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}

extern "system" fn hear(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match message {
        WM_COMMAND if wparam.0 as u16 == SAVE => println!("saved"),
        WM_COMMAND if wparam.0 as u16 == BUTTON => println!("pressed"),
        // Asks what is in the box by now.
        WM_APP => unsafe {
            let mut text = [0u16; 256];
            let length = GetWindowTextW(GetDlgItem(Some(window), BOX).unwrap(), &mut text);
            println!("text {:?}", String::from_utf16_lossy(&text[..length as usize]));
        },
        _ => return unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
    LRESULT(0)
}
