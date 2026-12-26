//! `ferb doctor`: what on this PC could spoil a test or a measurement.
use std::process::Command;

#[test]
fn it_says_how_the_machine_is() {
    let output = Command::new(env!("CARGO_BIN_EXE_ferb"))
        .arg("doctor")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let said = String::from_utf8_lossy(&output.stdout).into_owned();
    for topic in [
        "anti-cheat:",
        "antivirus:",
        "memory:",
        "disk:",
        "screen:",
        "monitor:",
    ] {
        let about = |mark: &str| {
            said.lines()
                .any(|line| line.starts_with(&format!("{mark} {topic}")))
        };
        assert!(about("ok  ") || about("warn"), "nothing about {topic}\n{said}");
    }
}
