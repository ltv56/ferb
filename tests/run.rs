//! Runs the real program with a small app, as a test script would.
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CloseHandle, WAIT_TIMEOUT};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

fn app() -> PathBuf {
    let tool = PathBuf::from(env!("CARGO_BIN_EXE_ferb"));
    tool.with_file_name("examples").join("app.exe")
}

fn tool(options: &[&str], args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ferb"));
    command.arg("run").args(options).arg("--").arg(app()).args(args);
    command
}

fn run(args: &[&str]) -> Output {
    tool(&[], args).output().unwrap()
}

fn said(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

fn told(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).trim().to_owned()
}

fn is_running(id: u32) -> bool {
    unsafe {
        let Ok(process) = OpenProcess(PROCESS_SYNCHRONIZE, false, id) else {
            return false;
        };
        let running = WaitForSingleObject(process, 0) == WAIT_TIMEOUT;
        CloseHandle(process).unwrap();
        running
    }
}

/// Windows ends a job a moment after its last handle is gone.
fn ends(id: u32) -> bool {
    let end = Instant::now() + Duration::from_secs(3);
    while Instant::now() < end {
        if !is_running(id) {
            return true;
        }
        sleep(Duration::from_millis(10));
    }
    false
}

#[test]
fn there_are_three_outcomes() {
    for (code, outcome, answer) in [("0", "PASS", 0), ("3", "FAIL", 1), ("77", "NOT COUNTED", 77)] {
        let output = run(&["exit", code]);
        assert!(told(&output).starts_with(outcome), "{code}: {}", told(&output));
        assert_eq!(output.status.code(), Some(answer));
    }
    assert!(told(&run(&["exit", "3"])).contains("exit code 3"));
}

#[test]
fn a_program_that_is_not_there_is_an_error_and_no_outcome() {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ferb"));
    let output = command
        .args(["run", "--", "no-such-program-here"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(
        told(&output).contains("no-such-program-here"),
        "{}",
        told(&output)
    );
}

#[test]
fn every_run_has_a_desktop_of_its_own() {
    let names = [said(&run(&["desktop"])), said(&run(&["desktop"]))];
    assert!(names.iter().all(|name| name.starts_with("ferb-")), "{names:?}");
    assert_ne!(names[0], names[1]);
}

#[test]
fn arguments_arrive_as_they_were_given() {
    let args = [
        "",
        "a b",
        "say \"hi\"",
        r"C:\with space\",
        r#"\\" x"#,
        "chú ý",
        "50%",
    ];
    let output = run(&[&["say"][..], &args].concat());
    let expected: Vec<String> = args.iter().map(|arg| format!("[{arg}]")).collect();
    assert_eq!(said(&output).lines().collect::<Vec<_>>(), expected);
}

#[test]
fn an_app_that_hangs_is_stopped_and_fails() {
    let start = Instant::now();
    let output = tool(&["--timeout", "1"], &["sleep"]).output().unwrap();
    assert!(start.elapsed() < Duration::from_secs(5));
    assert_eq!(output.status.code(), Some(1));
    assert!(
        told(&output).contains("still running after 1 s"),
        "{}",
        told(&output)
    );
    assert!(ends(said(&output).parse().unwrap()));
}

#[test]
fn what_the_app_leaves_behind_is_stopped_too() {
    // Its output goes nowhere: a pipe would stay open for as long as the one left behind lives.
    let mut child = tool(&[], &["leave-one"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let ids: Vec<String> = lines.by_ref().map_while(Result::ok).collect();
    let left = ids
        .iter()
        .find_map(|line| line.strip_prefix("left "))
        .unwrap()
        .parse()
        .unwrap();
    assert!(child.wait().unwrap().success());
    assert!(ends(left));
}

#[test]
fn nothing_is_left_when_the_tool_itself_is_killed() {
    let mut child = tool(&[], &["sleep"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let id = line.trim().parse().unwrap();
    assert!(is_running(id));
    child.kill().unwrap();
    child.wait().unwrap();
    assert!(ends(id));
}

#[test]
fn a_window_that_wants_the_front_does_not_get_it() {
    let mut child = tool(&[], &["window"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let id: u32 = line.trim().parse().unwrap();
    let mut looks = 0;
    // Only whether it is ours counts. The user may change windows meanwhile.
    while child.try_wait().unwrap().is_none() {
        let mut front = 0;
        unsafe { GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut front)) };
        assert_ne!(front, id);
        looks += 1;
        sleep(Duration::from_millis(5));
    }
    assert!(looks > 20, "looked only {looks} times");
}
