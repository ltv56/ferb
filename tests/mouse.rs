//! A window under a mouse that only the test has.
use std::path::PathBuf;
use std::process::{Command, Stdio};

use ferb::pointer::Pointer;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    MOD_ALT, MOD_CONTROL, MOD_SHIFT, RegisterHotKey, UnregisterHotKey, VK_F24,
};

fn tool() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ferb"));
    command.env_remove("FERB_POINTER");
    command
}

/// What the window felt, one line for each command.
fn drive(commands: &[&str]) -> Vec<String> {
    drive_as("drive", commands)
}

fn drive_as(mode: &str, commands: &[&str]) -> Vec<String> {
    let pad = PathBuf::from(env!("CARGO_BIN_EXE_ferb"))
        .with_file_name("examples")
        .join("pad.exe");
    let output = tool()
        .args(["run", "--timeout", "20", "--"])
        .arg(pad)
        .arg(mode)
        .args(commands)
        .output()
        .unwrap();
    let told = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(output.status.success(), "{told}");
    let said = String::from_utf8_lossy(&output.stdout).into_owned();
    let mut lines = said.lines().map(str::to_owned);
    assert_eq!(lines.next().unwrap(), "pointer of its own: true");
    assert_eq!(lines.next().unwrap(), "shown");
    lines.collect()
}

#[test]
fn the_app_sees_the_pointer_where_the_test_puts_it() {
    let felt = drive(&["move 60 70 0", "move 150 100 0"]);
    assert_eq!(
        felt[0],
        "move 10 20 | cursor true 60 70 held false keys 0 | 1 moves"
    );
    assert_eq!(
        felt[1],
        "move 100 50 | cursor true 150 100 held false keys 0 | 2 moves"
    );
}

#[test]
fn a_button_stays_down_until_it_is_let_go() {
    let felt = drive(&["move 60 70 0", "down", "move 80 90 0", "up", "move 81 91 0"]);
    assert_eq!(felt[1], "down 10 20 | cursor true 60 70 held true keys 1");
    assert!(
        felt[2].starts_with("move 30 40 | cursor true 80 90 held true keys 1"),
        "{}",
        felt[2]
    );
    assert_eq!(felt[3], "up 30 40 | cursor true 80 90 held false keys 0");
    assert!(felt[4].contains("held false keys 0"), "{}", felt[4]);
}

#[test]
fn a_window_that_took_the_mouse_gets_it_outside_too() {
    let felt = drive(&["move 60 70 0", "down", "move 900 20 0", "up"]);
    assert!(felt[2].starts_with("move 850 -30"), "{}", felt[2]);
    assert_eq!(felt[3], "up 850 -30 | cursor true 900 20 held false keys 0");
}

#[test]
fn a_title_bar_that_the_app_draws_is_told_of_the_mouse() {
    // The pad is at 50 50: its button is at the right end of the bar, and 340 60 is on it.
    let felt = drive_as(
        "drive-titled",
        &["move 340 60 0", "down", "up", "move 100 60 0", "move 100 150 0"],
    );
    // 20 is the close button and 2 the bar itself, as Windows numbers them.
    assert!(felt[0].starts_with("move 290 10 | on 20 |"), "{}", felt[0]);
    assert!(felt[1].starts_with("down 290 10 | on 20 |"), "{}", felt[1]);
    assert!(felt[2].starts_with("up 290 10 | on 20 |"), "{}", felt[2]);
    assert!(felt[3].starts_with("move 50 10 | on 2 |"), "{}", felt[3]);
    // Below the bar it is the client area again.
    assert!(
        felt[4].starts_with("move 50 100 | cursor true 100 150"),
        "{}",
        felt[4]
    );
}

#[test]
fn a_window_is_told_that_the_pointer_has_left_only_when_it_has() {
    let felt = drive_as(
        "drive-titled",
        &[
            "move 340 60 0",
            "down",
            "up",
            "move 100 60 0",
            "move 100 150 0",
            "move 340 60 0",
            "away 900 500 0",
            "move 340 60 0",
        ],
    );
    let gone = |line: &str| line.rsplit(' ').next().unwrap().to_owned();
    // It stays on the bar: nothing has left, though the app asks at every move.
    assert_eq!(
        [&felt[0], &felt[1], &felt[2], &felt[3]].map(|line| gone(line)),
        ["0"; 4]
    );
    // From the bar to the part below and back, both are left once.
    assert_eq!(gone(&felt[5]), "2", "{}", felt[5]);
    // And the whole window once.
    assert_eq!(gone(&felt[6]), "3", "{}", felt[6]);
}

#[test]
fn a_window_that_does_not_answer_where_the_pointer_is_cannot_be_told() {
    let pad = PathBuf::from(env!("CARGO_BIN_EXE_ferb"))
        .with_file_name("examples")
        .join("pad.exe");
    let output = tool()
        .args(["run", "--timeout", "40", "--"])
        .arg(pad)
        .args(["script", "may|mouse|move|60|70|0", "may|mouse|down", "held"])
        .env("PAD_HANG", "1")
        .output()
        .unwrap();
    let told = String::from_utf8_lossy(&output.stderr);
    let said = String::from_utf8_lossy(&output.stdout);
    assert!(told.contains("does not answer"), "{told}");
    // Not counted, both times, and no button is down that the window never heard of.
    let said: Vec<&str> = said.lines().collect();
    assert_eq!(said, ["exit 77", "exit 77", "held 0"], "{told}");
}

#[test]
fn the_pointer_glides_and_does_not_jump() {
    let felt = drive(&["move 60 60 0", "move 160 60 80"]);
    // The one before, and a step for every 10 of the 80 ms.
    assert!(felt[1].ends_with("| 9 moves"), "{}", felt[1]);
}

#[test]
fn it_never_touches_the_mouse_of_the_user() {
    // Outside of a run there is only that one.
    let output = tool().args(["mouse", "move", "10", "10"]).output().unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("inside `ferb run`"));
}

#[test]
fn a_leaked_variable_does_not_open_the_desktop_of_the_user() {
    // A real page, so that only the desktop can be the reason.
    let name = format!("ferb-leak-{}", std::process::id());
    let _page = Pointer::create(&name).unwrap();
    // Far off every screen: should it ever get through, no window is there to hear it.
    let away = ["mouse", "move", "-30000", "-30000", "0"];
    let output = tool().env("FERB_POINTER", &name).args(away).output().unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("inside `ferb run`"));
}

#[test]
fn a_button_does_not_go_down_over_nothing() {
    let down = [env!("CARGO_BIN_EXE_ferb"), "mouse", "down"];
    let output = tool()
        .args(["run", "--timeout", "20", "--"])
        .args(down)
        .output()
        .unwrap();
    let told = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{told}");
    assert!(
        told.contains("no window under the pointer") && told.contains("exit code 2"),
        "{told}"
    );
}

#[test]
fn an_app_outside_of_a_run_keeps_the_real_mouse() {
    // SAFETY: on Windows a variable may be changed with any number of threads.
    unsafe { std::env::remove_var("FERB_POINTER") };
    assert!(!ferb::use_test_pointer().unwrap());
    // A run that cannot be reached is an error. The app must not go on with the mouse of the user.
    unsafe { std::env::set_var("FERB_POINTER", "ferb-nothing-here") };
    assert!(ferb::use_test_pointer().is_err());
}

#[test]
fn a_place_on_no_screen_is_refused() {
    let away = [env!("CARGO_BIN_EXE_ferb"), "mouse", "move", "-30000", "-30000"];
    let output = tool()
        .args(["run", "--timeout", "20", "--"])
        .args(away)
        .output()
        .unwrap();
    let told = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{told}");
    assert!(told.contains("-30000 -30000 is on no screen"), "{told}");
}

/// Run it with `cargo test -- --ignored`. It fails, saying so, on a PC where nothing is scaled.
#[test]
#[ignore = "needs a monitor scaled above 100%"]
fn an_app_that_is_not_dpi_aware_gets_the_pointer_in_its_own_pixels() {
    let pad = PathBuf::from(env!("CARGO_BIN_EXE_ferb"))
        .with_file_name("examples")
        .join("pad.exe");
    let output = tool()
        .args(["run", "--timeout", "20", "--"])
        .arg(pad)
        .arg("scaled")
        .output()
        .unwrap();
    let told = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{told}");
    // Where the message says the pointer is in the window, and where asking for it puts it.
    let said = String::from_utf8_lossy(&output.stdout);
    let places: Vec<i32> = said
        .split_whitespace()
        .filter_map(|word| word.parse().ok())
        .collect();
    let [x, y, asked_x, asked_y] = places[..] else {
        panic!("{said}")
    };
    assert!((x - asked_x).abs() <= 1 && (y - asked_y).abs() <= 1, "{said}");
}

/// All desktops share one list of hotkeys, so an app under test would take one from the user.
#[test]
fn an_app_under_test_takes_no_hotkey_from_the_user() {
    let held = std::env::temp_dir().join(format!("ferb-hotkey-{}", std::process::id()));
    let _ = std::fs::remove_file(&held);
    let pad = PathBuf::from(env!("CARGO_BIN_EXE_ferb"))
        .with_file_name("examples")
        .join("pad.exe");
    let mut run = tool();
    run.args(["run", "--timeout", "20", "--"]).arg(pad).arg("hotkey");
    let run = run.arg(&held).stdout(Stdio::piped()).spawn().unwrap();
    for _ in 0..1000 {
        if held.exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let keys = MOD_CONTROL | MOD_ALT | MOD_SHIFT;
    let ours = unsafe { RegisterHotKey(None, 1, keys, VK_F24.0.into()) };
    let _ = unsafe { UnregisterHotKey(None, 1) };
    std::fs::remove_file(&held).expect("the app did not start");
    let output = run.wait_with_output().unwrap();
    assert!(output.status.success());
    let said = String::from_utf8_lossy(&output.stdout);
    assert_eq!(said.trim(), "the app has its hotkey: true");
    ours.expect("the app under test holds the hotkey of the user");
}
