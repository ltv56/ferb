//! `ferb type`, `ferb key` and `ferb mouse wheel`: keys and the wheel for the app of a run, never for the user.
use std::path::PathBuf;
use std::process::{Command, Output};

const TOOL: &str = env!("CARGO_BIN_EXE_ferb");

fn example(name: &str) -> PathBuf {
    PathBuf::from(TOOL)
        .with_file_name("examples")
        .join(format!("{name}.exe"))
}

fn run(program: &str, arguments: &[&str]) -> Output {
    let mut run = Command::new(TOOL);
    run.env_remove("FERB_POINTER")
        .args(["run", "--timeout", "60", "--"])
        .arg(example(program));
    run.args(arguments).output().unwrap()
}

/// What the app said while these commands were run on it.
fn keys(mode: &str, commands: &[&str]) -> String {
    let arguments: Vec<&str> = std::iter::once(mode).chain(commands.iter().copied()).collect();
    let output = run("keys", &arguments);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// What is in the box at the end.
fn text(said: &str) -> &str {
    said.lines().last().unwrap().strip_prefix("text ").unwrap()
}

#[test]
fn text_is_typed_as_it_is() {
    let said = keys(
        "script",
        &["type|ferb-keys|Héllo, thế giới!", "type|ferb-keys|\nsecond"],
    );
    assert_eq!(text(&said), r#""Héllo, thế giới!\r\nsecond""#, "{said}");
    // As the Enter key types it, which is what an app of its own drawing looks for.
    assert!(said.contains("char 13 ") && !said.contains("char 10 "), "{said}");
}

#[test]
fn a_key_that_closes_the_window_was_still_sent() {
    let said = keys("script", &["key|ferb-keys|esc"]);
    assert_eq!(said.lines().last().unwrap(), "closed", "{said}");
}

#[test]
fn keys_edit_the_text() {
    let commands = [
        "type|ferb-keys|abc",
        "key|ferb-keys|backspace",
        "key|ferb-keys|home",
        "key|ferb-keys|delete",
    ];
    let said = keys("script", &commands);
    assert_eq!(text(&said), r#""b""#, "{said}");
    let said = keys(
        "script",
        &["key|ferb-keys|a", "key|ferb-keys|enter", "key|ferb-keys|shift+b"],
    );
    assert_eq!(text(&said), r#""a\r\nB""#, "{said}");
}

#[test]
fn a_shortcut_reaches_the_app_and_its_keys_are_let_go_after() {
    for mode in ["script", "script-plain"] {
        let said = keys(mode, &["key|ferb-keys|ctrl+s", "key|ferb-keys|d"]);
        assert!(said.contains("saved"), "{mode}: {said}");
        // Asked in the way apps ask, Ctrl is down for the S, and up again for the D.
        assert!(
            said.contains("down 83 ctrl true shift false alt false"),
            "{mode}: {said}"
        );
        assert!(
            said.contains("down 68 ctrl false shift false alt false"),
            "{mode}: {said}"
        );
        assert_eq!(text(&said), r#""d""#, "{mode}: {said}");
    }
}

#[test]
fn a_key_with_alt_is_a_system_key() {
    let said = keys("script", &["key|ferb-keys|alt+x"]);
    assert!(
        said.contains("sysdown 88 ctrl false shift false alt true"),
        "{said}"
    );
}

#[test]
fn what_is_no_key_is_refused() {
    for combo in ["ctrl+", "hyper+a", "ctrl+enterr", "win+r"] {
        let output = run("keys", &["script", &format!("key|ferb-keys|{combo}")]);
        assert!(!output.status.success(), "{combo}");
    }
    let output = run("keys", &["script", "type|no such window|x"]);
    assert_eq!(
        output.status.code(),
        Some(1),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn the_wheel_turns_over_the_window_under_the_pointer() {
    let output = run("pad", &["drive", "move 60 70 0", "wheel -3", "wheel 1 across"]);
    let said = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(said.contains("wheel -360 at 60 70"), "{said}");
    assert!(said.contains("wheel across 120 at 60 70"), "{said}");
}
