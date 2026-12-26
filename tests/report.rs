//! `ferb run --report`: what a run leaves behind for who was not there.
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn run(report: &Path, commands: &[&str]) -> Output {
    let tool = PathBuf::from(env!("CARGO_BIN_EXE_ferb"));
    let pad = tool.with_file_name("examples").join("pad.exe");
    let mut run = Command::new(tool);
    run.env_remove("FERB_POINTER")
        .args(["run", "--timeout", "30", "--report"])
        .arg(report);
    run.arg("--")
        .arg(pad)
        .arg("script")
        .args(commands)
        .output()
        .unwrap()
}

fn folder(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("ferb-report-{}-{name}", std::process::id()))
}

fn read(report: &Path, file: &str) -> String {
    std::fs::read_to_string(report.join(file)).unwrap_or_else(|error| panic!("{file}: {error}"))
}

/// PowerShell reads it, so that a wrong comma or an unescaped letter shows.
fn value(report: &Path, expression: &str) -> String {
    let file = report.join("result.json");
    let script = format!(
        "$r = Get-Content -Raw -Encoding utf8 '{}' | ConvertFrom-Json; {expression}",
        file.display()
    );
    let output = Command::new("powershell")
        .args(["-NoProfile", "-Command", &script])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

#[test]
fn a_run_that_passes_leaves_its_steps_and_what_it_said() {
    let report = folder("pass");
    let output = run(
        &report,
        &[
            "wait|window|ferb-pad",
            "mouse|move|60|70|0",
            "check|ferb-pad|C:\\Windows\\notepad.exe",
        ],
    );
    assert_eq!(
        output.status.code(),
        Some(77),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(value(&report, "$r.outcome"), "NOT COUNTED");
    assert_eq!(value(&report, "$r.exit"), "77");
    assert_eq!(value(&report, "$r.program[1]"), "script");
    let steps = value(
        &report,
        "$r.steps | ForEach-Object { '{0} {1}' -f $_.command.Split(' ')[0], $_.exit }",
    );
    assert_eq!(steps.replace('\r', ""), "wait 0\nmouse 0\ncheck 77");
    assert!(value(&report, "$r.steps[2].command").ends_with(r"C:\Windows\notepad.exe"));
    assert!(value(&report, "$r.steps[2].why").contains("is the window of"));
    // Still passed on to who ran it, and kept in a file.
    let said = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(
        said.contains("is the window of") && read(&report, "output.log").contains("is the window of"),
        "{said}"
    );
    std::fs::remove_dir_all(report).unwrap();
}

#[test]
fn a_run_that_fails_leaves_pictures_of_what_was_there() {
    let report = folder("fail");
    let output = run(
        &report,
        &["wait|window|ferb-pad", "wait|pixel|ferb-pad|10|10|ff0000|100"],
    );
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(value(&report, "$r.outcome"), "FAIL");
    assert_eq!(value(&report, "$r.pictures[0]"), "window-1.png");
    assert!(
        std::fs::read(report.join("window-1.png"))
            .unwrap()
            .starts_with(b"\x89PNG")
    );
    std::fs::remove_dir_all(report).unwrap();
}

#[test]
fn a_later_run_leaves_nothing_of_an_earlier_one() {
    let report = folder("twice");
    run(&report, &["wait|window|no-such|100"]);
    assert!(report.join("window-1.png").exists());
    let output = run(&report, &["wait|window|ferb-pad"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(!report.join("window-1.png").exists());
    assert_eq!(value(&report, "@($r.steps).Count"), "1");
    std::fs::remove_dir_all(report).unwrap();
}
