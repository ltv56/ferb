//! `ferb check`: a result counts only if it is about the right program, built from the sources as they are.
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn example(name: &str) -> PathBuf {
    let tool = PathBuf::from(env!("CARGO_BIN_EXE_ferb"));
    tool.with_file_name("examples").join(format!("{name}.exe"))
}

/// Checks the window of the pad.
fn check(rest: &[&Path]) -> Output {
    let mut command = String::from("check|ferb-pad");
    for part in rest {
        command.push('|');
        command.push_str(part.to_str().unwrap());
    }
    let mut run = Command::new(env!("CARGO_BIN_EXE_ferb"));
    run.env_remove("FERB_POINTER")
        .args(["run", "--timeout", "30", "--"])
        .arg(example("pad"));
    run.args(["script", "wait|window|ferb-pad", &command])
        .output()
        .unwrap()
}

fn told(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn folder(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("ferb-check-{}-{name}", std::process::id()));
    std::fs::create_dir_all(folder.join("target")).unwrap();
    folder
}

#[test]
fn the_right_program_is_named_with_the_mark_of_its_file() {
    let output = check(&[&example("pad")]);
    assert!(output.status.success(), "{}", told(&output));
    let certutil = Command::new("certutil")
        .arg("-hashfile")
        .arg(example("pad"))
        .arg("SHA256")
        .output()
        .unwrap();
    let certutil = String::from_utf8_lossy(&certutil.stdout).into_owned();
    let hash = certutil.lines().nth(1).unwrap().trim();
    let said = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(
        hash.len() == 64 && said.contains(&format!("sha256 {hash}")),
        "{hash}\n{said}"
    );
}

#[test]
fn another_program_is_not_counted() {
    let output = check(&[&example("app")]);
    assert_eq!(output.status.code(), Some(77), "{}", told(&output));
    assert!(told(&output).contains("is the window of"), "{}", told(&output));
}

#[test]
fn a_build_older_than_a_source_is_not_counted() {
    let sources = folder("newer");
    // What a build writes is not a source.
    std::fs::write(sources.join("target").join("built"), "x").unwrap();
    let fresh = check(&[&example("pad"), &sources]);
    assert!(fresh.status.success(), "{}", told(&fresh));
    std::fs::write(sources.join("lib.rs"), "changed").unwrap();
    let stale = check(&[&example("pad"), &sources]);
    assert_eq!(stale.status.code(), Some(77), "{}", told(&stale));
    assert!(
        told(&stale).contains("older than") && told(&stale).contains("lib.rs"),
        "{}",
        told(&stale)
    );
    std::fs::remove_dir_all(sources).unwrap();
}
