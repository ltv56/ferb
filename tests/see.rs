//! Pictures of a window, and waiting for what an app does.
use std::path::PathBuf;
use std::process::{Command, Output};
use std::time::{Duration, Instant};

fn tool() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ferb"));
    command.env_remove("FERB_POINTER");
    command
}

/// The pad, and these commands of the tool on it.
fn on_the_pad(commands: &[&str]) -> Output {
    let pad = PathBuf::from(env!("CARGO_BIN_EXE_ferb"))
        .with_file_name("examples")
        .join("pad.exe");
    let mut run = tool();
    run.args(["run", "--timeout", "30", "--"])
        .arg(pad)
        .arg("script")
        .args(commands);
    run.output().unwrap()
}

fn told(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn temporary(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("ferb-see-{}-{name}", std::process::id()))
}

#[test]
fn a_test_waits_for_the_colour_that_a_press_brings_and_takes_a_picture() {
    let picture = temporary("pad.png");
    let shot = format!("shot|ferb-pad|{}", picture.display());
    let output = on_the_pad(&[
        "wait|window|ferb-pad",
        "wait|pixel|ferb-pad|10|10|008000",
        &shot,
        "mouse|move|60|70|0",
        "mouse|down",
        "wait|pixel|ferb-pad|10|10|ff0000",
        "mouse|up",
    ]);
    assert!(output.status.success(), "{}", told(&output));
    // The start of a PNG file: its mark, then the width and the height of the window.
    let bytes = std::fs::read(&picture).unwrap();
    assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
    assert_eq!(
        (&bytes[16..20], &bytes[20..24]),
        (&300u32.to_be_bytes()[..], &200u32.to_be_bytes()[..])
    );
    std::fs::remove_file(picture).unwrap();
}

#[test]
fn what_does_not_happen_in_time_fails_and_says_what_it_saw() {
    for (wait, seen) in [
        ("wait|pixel|ferb-pad|10|10|123456|200", "it is 008000"),
        ("wait|pixel|ferb-pad|10|10|changed|200", "it is still 008000"),
        ("wait|pixel|ferb-pad|900|10|008000|200", "is not in the window"),
        ("wait|window|no-such-window|200", "no window"),
    ] {
        // Painted first: on a slow PC the first paint itself is a change.
        let output = on_the_pad(&["wait|pixel|ferb-pad|10|10|008000", wait]);
        assert_eq!(output.status.code(), Some(1), "{wait}: {}", told(&output));
        assert!(told(&output).contains(seen), "{wait}: {}", told(&output));
    }
}

#[test]
fn a_line_that_comes_later_is_waited_for() {
    let log = temporary("app.log");
    std::fs::write(&log, "started\n").unwrap();
    let writer = std::thread::spawn({
        let log = log.clone();
        move || {
            std::thread::sleep(Duration::from_millis(300));
            std::fs::write(log, "started\nsaved 3 items\n").unwrap();
        }
    });
    let start = Instant::now();
    let found = tool()
        .args(["wait", "line"])
        .arg(&log)
        .args(["saved 3", "5000"])
        .status()
        .unwrap();
    assert!(found.success() && start.elapsed() >= Duration::from_millis(300));
    writer.join().unwrap();
    let missed = tool()
        .args(["wait", "line"])
        .arg(&log)
        .args(["deleted", "200"])
        .status()
        .unwrap();
    assert_eq!(missed.code(), Some(1));
    std::fs::remove_file(log).unwrap();
}

#[test]
fn windows_of_the_user_are_not_looked_at() {
    for command in [
        &["shot", "Shell_TrayWnd", "taskbar.png"][..],
        &["wait", "window", "Shell_TrayWnd"],
    ] {
        let output = tool().args(command).output().unwrap();
        assert_eq!(output.status.code(), Some(2), "{command:?}");
        assert!(
            told(&output).contains("inside `ferb run`"),
            "{command:?}: {}",
            told(&output)
        );
    }
}
