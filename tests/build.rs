//! `ferb build`: heavy work takes turns, and waits for a machine that can take it.
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

const TOOL: &str = env!("CARGO_BIN_EXE_ferb");

fn app() -> PathBuf {
    PathBuf::from(TOOL).with_file_name("examples").join("app.exe")
}

/// As from a terminal: not inside a build, and with no number of jobs of its own. Each test has its own queue.
fn build(queue: &str, options: &[&str]) -> Command {
    let mut command = Command::new(TOOL);
    command.env_remove("FERB_BUILD").env_remove("CARGO_BUILD_JOBS");
    command.env("FERB_QUEUE", format!("ferb-test-{}-{queue}", std::process::id()));
    // It asks nothing of the PC the tests run on, unless the test says so.
    command
        .arg("build")
        .args(["--memory", "0", "--disk", "0"])
        .args(options)
        .arg("--");
    command
}

fn told(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn file(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("ferb-build-{}-{name}", std::process::id()));
    let _ = std::fs::remove_file(&path);
    path
}

fn lines(path: &Path) -> Vec<String> {
    let said = std::fs::read_to_string(path).unwrap_or_default();
    said.lines()
        .map(|line| line.split(' ').next().unwrap().to_owned())
        .collect()
}

fn wait_for(path: &Path) {
    let end = Instant::now() + Duration::from_secs(60);
    while lines(path).is_empty() {
        assert!(Instant::now() < end, "nothing started");
        sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_build_runs_and_gives_back_its_exit_code() {
    let output = build("code", &[])
        .arg(app())
        .args(["exit", "3"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(3), "{}", told(&output));
    assert!(told(&output).contains("committed at most"), "{}", told(&output));
}

#[test]
fn two_builds_do_not_run_at_once() {
    let stamps = file("turns");
    let one = || {
        let mut run = build("turns", &[]);
        run.arg(app()).arg("stamp").arg(&stamps).arg("500");
        run.stderr(Stdio::piped()).spawn().unwrap()
    };
    let runs = [one(), one()];
    for run in runs {
        let output = run.wait_with_output().unwrap();
        assert!(output.status.success(), "{}", told(&output));
    }
    assert_eq!(lines(&stamps), ["start", "end", "start", "end"]);
    std::fs::remove_file(stamps).unwrap();
}

#[test]
fn a_build_that_is_killed_frees_the_queue_and_takes_its_work_with_it() {
    let stamps = file("killed");
    let mut first = build("killed", &[])
        .arg(app())
        .arg("stamp")
        .arg(&stamps)
        .arg("5000")
        .spawn()
        .unwrap();
    wait_for(&stamps);
    first.kill().unwrap();
    first.wait().unwrap();
    let output = build("killed", &["--wait", "60"])
        .arg(app())
        .args(["exit", "0"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", told(&output));
    // Were it still there, it would have written its end by now.
    sleep(Duration::from_millis(5500));
    assert_eq!(lines(&stamps), ["start"]);
    std::fs::remove_file(stamps).unwrap();
}

#[test]
fn a_build_inside_a_build_does_not_wait_for_it() {
    let mut outer = build("inside", &[]);
    outer
        .args([TOOL, "build", "--wait", "5", "--"])
        .arg(app())
        .args(["exit", "0"]);
    let output = outer.output().unwrap();
    assert!(output.status.success(), "{}", told(&output));
}

#[test]
fn too_little_memory_or_disk_is_not_counted() {
    for (option, word) in [("--memory", "memory"), ("--disk", "disk")] {
        let mut run = build("short", &[option, "1000000", "--wait", "0"]);
        let output = run.arg(app()).args(["exit", "0"]).output().unwrap();
        assert_eq!(output.status.code(), Some(77), "{}", told(&output));
        assert!(told(&output).contains(word), "{}", told(&output));
    }
}

#[test]
fn the_number_of_jobs_is_chosen_unless_one_is_set() {
    let said = |command: &mut Command| {
        let output = command
            .arg(app())
            .args(["env", "CARGO_BUILD_JOBS"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", told(&output));
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    };
    let cores = std::thread::available_parallelism().unwrap().get();
    let jobs: usize = said(&mut build("jobs", &[])).parse().unwrap();
    assert!((1..=cores).contains(&jobs), "{jobs}");
    assert_eq!(said(build("jobs", &[]).env("CARGO_BUILD_JOBS", "7")), "7");
}

#[test]
fn a_build_that_takes_too_long_is_stopped() {
    let start = Instant::now();
    let output = build("long", &["--timeout", "1"])
        .arg(app())
        .arg("sleep")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{}", told(&output));
    assert!(
        told(&output).contains("still running after 1 s"),
        "{}",
        told(&output)
    );
    assert!(start.elapsed() < Duration::from_secs(20));
}
