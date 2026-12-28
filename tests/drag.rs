//! A real drag and drop between two apps, under the mouse that only the test has.
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use ferb::pointer::TURN;
use windows::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject};
use windows::core::HSTRING;

fn tool() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ferb"));
    command.env_remove("FERB_POINTER");
    command
}

fn example(name: &str) -> PathBuf {
    let tool = PathBuf::from(env!("CARGO_BIN_EXE_ferb"));
    tool.with_file_name("examples").join(format!("{name}.exe"))
}

fn file(name: &str) -> String {
    let path = std::env::temp_dir().join(format!("ferb-drag-{}-{name}.txt", std::process::id()));
    std::fs::write(&path, name).unwrap();
    long(&path)
}

/// TEMP may hold short names, as `RUNNER~1`, and an app is told the long ones.
fn long(path: &std::path::Path) -> String {
    let path = path.canonicalize().unwrap();
    path.to_str().unwrap().trim_start_matches(r"\\?\").to_owned()
}

fn drag(file: &str) -> Command {
    scripted("drive", file)
}

fn scripted(script: &str, file: &str) -> Command {
    let mut command = tool();
    command
        .args(["run", "--timeout", "40", "--"])
        .arg(example("drag"))
        .arg(script)
        .arg(file);
    command
}

fn assert_arrived(output: &Output, file: &str) {
    let said = String::from_utf8_lossy(&output.stdout);
    let told = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{told}{said}");
    assert!(said.contains(&format!("target: got {file}")), "{said}");
    assert!(said.contains("source: dropped"), "{said}");
}

#[test]
fn a_file_is_dragged_from_one_app_into_another() {
    let file = file("one");
    assert_arrived(&drag(&file).output().unwrap(), &file);
    std::fs::remove_file(file).unwrap();
}

/// With a hand on the mouse, an app that was busy is told afterwards what happened, with the button as it was then.
/// `up` comes back once the drag is over, so that the test can move on, and another run can drag.
#[test]
fn up_waits_for_apps_that_are_slow_to_take_a_drag() {
    let file = file("past");
    let output = scripted("past", &file).output().unwrap();
    assert_arrived(&output, &file);
    let said = String::from_utf8_lossy(&output.stdout);
    assert!(
        said.contains("the drop was done when up returned: true"),
        "{said}"
    );
    std::fs::remove_file(format!("{file}.taken")).unwrap();
    std::fs::remove_file(file).unwrap();
}

/// A test moves on as soon as `down` is back, so it is not to come back before the app has taken the press.
#[test]
fn a_move_right_after_down_reaches_a_drag_that_starts_late() {
    let file = file("late");
    assert_arrived(&scripted("late", &file).output().unwrap(), &file);
    std::fs::remove_file(file).unwrap();
}

#[test]
fn four_runs_drag_at_once_and_each_file_arrives() {
    let files = ["a", "b", "c", "d"].map(file);
    let runs = files
        .each_ref()
        .map(|file| drag(file).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn());
    for (run, file) in runs.into_iter().zip(&files) {
        assert_arrived(&run.unwrap().wait_with_output().unwrap(), file);
        std::fs::remove_file(file).unwrap();
    }
}

#[test]
fn a_button_is_not_pressed_while_another_run_holds_one() {
    // This test stands for that other run.
    let turn = unsafe { CreateMutexW(None, false, &HSTRING::from(TURN)) }.unwrap();
    unsafe { WaitForSingleObject(turn, 60_000) };
    let down = [env!("CARGO_BIN_EXE_ferb"), "mouse", "down", "200"];
    let output = tool()
        .args(["run", "--timeout", "20", "--"])
        .args(down)
        .output()
        .unwrap();
    unsafe { ReleaseMutex(turn) }.unwrap();
    let told = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(77), "{told}");
    assert!(told.contains("another run"), "{told}");
}

/// A run that does `commands` on the pad and then stays, and what it has said up to a line with `until`.
fn staying(commands: &[&str], until: &str) -> std::process::Child {
    let mut command = tool();
    command
        .args(["run", "--timeout", "40", "--"])
        .arg(example("pad"))
        .arg("drive")
        .args(commands);
    let mut run = command.arg("sleep").stdout(Stdio::piped()).spawn().unwrap();
    let mut lines = BufReader::new(run.stdout.take().unwrap())
        .lines()
        .map(Result::unwrap);
    assert!(lines.any(|line| line.starts_with(until)));
    run
}

/// Another run can press, without waiting long for it.
fn assert_free() {
    let start = Instant::now();
    let mut next = tool();
    next.args(["run", "--timeout", "20", "--"]).arg(example("pad"));
    let output = next
        .args(["drive", "move 60 70 0", "down", "up"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(start.elapsed() < Duration::from_secs(10), "{:?}", start.elapsed());
}

#[test]
fn up_gives_the_turn_back_while_the_run_goes_on() {
    let mut first = staying(&["move 60 70 0", "down", "up"], "up");
    assert_free();
    first.kill().unwrap();
    first.wait().unwrap();
}

#[test]
fn a_run_that_is_killed_gives_its_turn_back() {
    let mut first = staying(&["move 60 70 0", "down"], "down");
    first.kill().unwrap();
    first.wait().unwrap();
    assert_free();
}
