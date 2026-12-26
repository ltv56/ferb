//! What the tests run: a small app that does as it is told.
use std::io::Write;
use std::process::{Command, exit};
use std::thread::sleep;
use std::time::Duration;

use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::StationsAndDesktops::{GetThreadDesktop, GetUserObjectInformationW, UOI_NAME};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, SW_SHOW, SetForegroundWindow, ShowWindow, WINDOW_EX_STYLE, WS_OVERLAPPEDWINDOW,
};
use windows::core::w;

const LONG: Duration = Duration::from_secs(60);

#[expect(clippy::zombie_processes, reason = "it is left behind on purpose")]
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("exit") => exit(args[1].parse().unwrap()),
        Some("say") => args[1..].iter().for_each(|arg| println!("[{arg}]")),
        Some("desktop") => println!("{}", desktop()),
        Some("sleep") => {
            println!("{}", std::process::id());
            sleep(LONG);
        }
        Some("env") => println!("{}", std::env::var(&args[1]).unwrap_or_default()),
        // Writes when it began and when it ended, to see whether two of these overlap.
        Some("stamp") => {
            let stamp = |what: &str| {
                let mut file = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(&args[1])
                    .unwrap();
                writeln!(file, "{what} {}", std::process::id()).unwrap();
            };
            stamp("start");
            sleep(Duration::from_millis(args[2].parse().unwrap()));
            stamp("end");
        }
        // Passes the 1st, 3rd and 5th time, and fails in between: each time adds a line to the file.
        Some("every-other") => {
            let mut file = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&args[1])
                .unwrap();
            writeln!(file, "again").unwrap();
            exit(i32::from(
                std::fs::read_to_string(&args[1])
                    .unwrap()
                    .lines()
                    .count()
                    .is_multiple_of(2),
            ));
        }
        Some("leave-one") => {
            let left = Command::new(std::env::current_exe().unwrap())
                .arg("sleep")
                .spawn()
                .unwrap();
            println!("left {}", left.id());
        }
        Some("window") => {
            show_window();
            println!("{}", std::process::id());
            sleep(Duration::from_secs(1));
        }
        _ => exit(9),
    }
}

fn desktop() -> String {
    let mut name = [0u16; 100];
    unsafe {
        let desktop = GetThreadDesktop(GetCurrentThreadId()).unwrap();
        let size = size_of_val(&name) as u32;
        GetUserObjectInformationW(
            HANDLE(desktop.0),
            UOI_NAME,
            Some(name.as_mut_ptr().cast()),
            size,
            None,
        )
        .unwrap();
    }
    String::from_utf16_lossy(&name).trim_end_matches('\0').to_owned()
}

/// Asks for the front as loudly as an app can.
fn show_window() {
    unsafe {
        let window = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("STATIC"),
            w!("ferb test"),
            WS_OVERLAPPEDWINDOW,
            50,
            50,
            300,
            200,
            None,
            None,
            None,
            None,
        )
        .unwrap();
        let _ = ShowWindow(window, SW_SHOW);
        let _ = SetForegroundWindow(window);
    }
}
