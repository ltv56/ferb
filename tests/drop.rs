//! `ferb drop`: a file that comes from outside, with the tool as the program it is dragged from.
use std::path::PathBuf;
use std::process::{Command, Output};

fn run(example: &str, args: &[&str]) -> Output {
    let tool = PathBuf::from(env!("CARGO_BIN_EXE_ferb"));
    let example = tool.with_file_name("examples").join(format!("{example}.exe"));
    let mut command = Command::new(tool);
    command
        .env_remove("FERB_POINTER")
        .args(["run", "--timeout", "30", "--"])
        .arg(example)
        .args(args);
    command.output().unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn file(name: &str) -> String {
    let path = std::env::temp_dir().join(format!("ferb-drop-{}-{name}.txt", std::process::id()));
    std::fs::write(&path, name).unwrap();
    long(&path)
}

/// TEMP may hold short names, as `RUNNER~1`, and an app is told the long ones.
fn long(path: &std::path::Path) -> String {
    let path = path.canonicalize().unwrap();
    path.to_str().unwrap().trim_start_matches(r"\\?\").to_owned()
}

#[test]
fn a_file_is_dropped_into_an_app() {
    let file = file("in");
    let output = run("drag", &["catch", "drop", &file, "500", "100"]);
    assert!(
        output.status.success(),
        "{}{}",
        text(&output.stdout),
        text(&output.stderr)
    );
    assert!(
        text(&output.stdout).contains(&format!("target: got {file}")),
        "{}",
        text(&output.stdout)
    );
    std::fs::remove_file(file).unwrap();
}

#[test]
fn an_app_that_takes_no_files_fails_the_drop() {
    let file = file("refused");
    let output = run("pad", &["script", &format!("drop|{file}|100|100")]);
    assert_eq!(output.status.code(), Some(1), "{}", text(&output.stderr));
    assert!(
        text(&output.stderr).contains("did not take"),
        "{}",
        text(&output.stderr)
    );
    std::fs::remove_file(file).unwrap();
}

#[test]
fn a_file_that_is_not_there_cannot_be_dropped() {
    let output = run("pad", &["script", "drop|no-such-file.txt|100|100"]);
    assert_eq!(output.status.code(), Some(1), "{}", text(&output.stderr));
    assert!(
        text(&output.stderr).contains("exit code 2"),
        "{}",
        text(&output.stderr)
    );
}
