//! A window with a text box and one shortcut, Ctrl+S, that says what keys do to it, and `keys script`, which runs
//! commands of the tool on such a window.
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio, exit};
use std::thread::sleep;
use std::time::Duration;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, SetFocus, VK_CONTROL, VK_MENU, VK_SHIFT};
use windows::Win32::UI::WindowsAndMessaging::{
    ACCEL, CreateAcceleratorTableW, CreateWindowExW, DefWindowProcW, DispatchMessageW, ES_AUTOVSCROLL,
    ES_MULTILINE, FCONTROL, FVIRTKEY, FindWindowW, GetDlgItem, GetMessageW, GetWindowTextW, HMENU, MSG,
    PostMessageW, RegisterClassW, TranslateAcceleratorW, TranslateMessage, WINDOW_EX_STYLE, WINDOW_STYLE,
    WM_APP, WM_CHAR, WM_COMMAND, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP, WNDCLASSW, WS_CHILD,
    WS_POPUP, WS_VISIBLE,
};
use windows::core::w;

const BOX: i32 = 1;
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
        let tool = std::env::var("FERB").unwrap();
        let status = Command::new(tool).args(command.split('|')).status().unwrap();
        if !status.success() {
            exit(status.code().unwrap());
        }
    }
    // Posted after all that the commands posted, so it is answered after them.
    sleep(Duration::from_millis(300));
    let window = unsafe { FindWindowW(w!("ferb-keys"), None) }.unwrap();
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
            200,
            Some(window),
            menu,
            None,
            None,
        )
        .unwrap();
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
