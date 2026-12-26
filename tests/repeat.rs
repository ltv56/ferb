//! `ferb run --repeat` and `--expect-fail`: a test that only passes sometimes, and one that passes whatever the app
//! does, are both found out.
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TOOL: &str = env!("CARGO_BIN_EXE_ferb");

fn app() -> String {
    let app = PathBuf::from(TOOL).with_file_name("examples").join("app.exe");
    app.to_str().unwrap().to_owned()
}

fn temporary(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("ferb-repeat-{}-{name}", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_dir_all(&path);
    path
}

/// `ferb run` with these options, of the test app told to do this.
fn run(options: &[&str], does: &[&str]) -> Output {
    let mut command = Command::new(TOOL);
    command.arg("run").args(options).arg("--").arg(app()).args(does);
    command.output().unwrap()
}

fn told(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn code(output: &Output) -> i32 {
    output.status.code().unwrap()
}

fn result(folder: &Path) -> String {
    std::fs::read_to_string(folder.join("result.json")).unwrap()
}

#[test]
fn a_test_that_passes_every_time_passes() {
    let output = run(&["--repeat", "3"], &["exit", "0"]);
    assert_eq!(code(&output), 0, "{}", told(&output));
    assert!(told(&output).contains("3 of 3 passed"), "{}", told(&output));
}

#[test]
fn a_test_that_passes_only_sometimes_fails_and_says_how_often() {
    let count = temporary("count");
    let output = run(&["--repeat", "4"], &["every-other", count.to_str().unwrap()]);
    assert_eq!(code(&output), 1, "{}", told(&output));
    assert!(
        told(&output).contains("2 of 4 passed, 2 failed, 0 not counted"),
        "{}",
        told(&output)
    );
    std::fs::remove_file(count).unwrap();
}

#[test]
fn what_is_never_counted_stays_so() {
    let output = run(&["--repeat", "2"], &["exit", "77"]);
    assert_eq!(code(&output), 77, "{}", told(&output));
    assert!(
        told(&output).contains("0 of 2 passed, 0 failed, 2 not counted"),
        "{}",
        told(&output)
    );
}

#[test]
fn each_time_starts_on_a_desktop_of_its_own() {
    let output = run(&["--repeat", "2"], &["desktop"]);
    let names = String::from_utf8_lossy(&output.stdout).into_owned();
    let names: Vec<&str> = names.lines().collect();
    assert_eq!(names.len(), 2, "{names:?}");
    assert_ne!(names[0], names[1]);
}

#[test]
fn what_cannot_be_run_is_not_tried_again() {
    let output = Command::new(TOOL)
        .args(["run", "--repeat", "3", "--", "no-such-program"])
        .output()
        .unwrap();
    assert_eq!(code(&output), 2, "{}", told(&output));
    assert_eq!(
        told(&output).matches("could not run").count(),
        1,
        "{}",
        told(&output)
    );
}

#[test]
fn each_time_has_its_report_and_nothing_old_stays() {
    let folder = temporary("report");
    let report = ["--report", folder.to_str().unwrap()];
    let output = run(&["--repeat", "3", report[0], report[1]], &["say", "hello"]);
    assert_eq!(code(&output), 0, "{}", told(&output));
    let all = result(&folder);
    assert!(
        all.contains("\"outcome\":\"PASS\"") && all.contains("\"runs\":3,\"passed\":3"),
        "{all}"
    );
    for number in ["1", "2", "3"] {
        assert!(result(&folder.join(number)).contains("\"outcome\":\"PASS\""));
        let log = std::fs::read_to_string(folder.join(number).join("output.log")).unwrap();
        assert!(log.contains("hello"), "{log}");
    }
    assert_eq!(
        code(&run(&["--repeat", "2", report[0], report[1]], &["exit", "1"])),
        1
    );
    assert!(
        result(&folder).contains("\"runs\":2,\"passed\":0,\"failed\":2"),
        "{}",
        result(&folder)
    );
    assert!(!folder.join("3").exists());
    assert_eq!(code(&run(&report, &["exit", "0"])), 0);
    assert!(!folder.join("1").exists() && !folder.join("2").exists());
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_broken_app_has_to_fail_the_test() {
    let caught = run(&["--expect-fail"], &["exit", "1"]);
    assert_eq!(code(&caught), 0, "{}", told(&caught));
    assert!(told(&caught).contains("PASS caught"), "{}", told(&caught));
    let missed = run(&["--expect-fail"], &["exit", "0"]);
    assert_eq!(code(&missed), 1, "{}", told(&missed));
    assert!(told(&missed).contains("broken on purpose"), "{}", told(&missed));
    assert_eq!(code(&run(&["--expect-fail"], &["exit", "77"])), 77);
    let late = run(&["--expect-fail", "--timeout", "1"], &["sleep"]);
    assert_eq!(code(&late), 0, "{}", told(&late));
}

#[test]
fn a_broken_app_has_to_fail_every_time_and_the_report_says_the_same() {
    let count = temporary("count-broken");
    let folder = temporary("report-broken");
    let options = [
        "--expect-fail",
        "--repeat",
        "2",
        "--report",
        folder.to_str().unwrap(),
    ];
    let output = run(&options, &["every-other", count.to_str().unwrap()]);
    assert_eq!(code(&output), 1, "{}", told(&output));
    assert!(
        told(&output).contains("1 of 2 passed, 1 failed"),
        "{}",
        told(&output)
    );
    assert!(result(&folder.join("1")).contains("\"outcome\":\"FAIL\""));
    assert!(result(&folder.join("2")).contains("\"outcome\":\"PASS\""));
    std::fs::remove_file(count).unwrap();
    std::fs::remove_dir_all(folder).unwrap();
}
