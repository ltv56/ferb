//! `ferb find`: where the thing with this name is, asked the way a screen reader asks.
use std::path::PathBuf;
use std::process::{Command, Output};

const TOOL: &str = env!("CARGO_BIN_EXE_ferb");

fn keys(commands: &[&str]) -> Output {
    let example = PathBuf::from(TOOL).with_file_name("examples").join("keys.exe");
    let mut run = Command::new(TOOL);
    run.env_remove("FERB_POINTER")
        .args(["run", "--timeout", "60", "--"])
        .arg(example);
    run.arg("script").args(commands).output().unwrap()
}

fn said(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn told(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn what_has_a_name_is_found_where_it_is() {
    let output = keys(&["find|ferb-keys|Press me"]);
    assert!(output.status.success(), "{}", told(&output));
    // The middle of a button 90 wide and 30 high, at 10, 165 in a window at 400, 50.
    assert_eq!(said(&output).lines().next(), Some("455 230"), "{}", said(&output));
}

#[test]
fn two_of_a_name_are_both_given() {
    let output = keys(&["find|ferb-keys|Twin"]);
    assert!(output.status.success(), "{}", told(&output));
    let places: Vec<String> = said(&output).lines().take(2).map(str::to_owned).collect();
    assert_eq!(places, ["550 230", "645 230"]);
    assert!(told(&output).contains("2 things are named"), "{}", told(&output));
}

#[test]
fn what_is_not_shown_is_not_found() {
    let row = keys(&["find|ferb-keys|row 0"]);
    assert!(row.status.success(), "{}", told(&row));
    for name in ["Not shown", "Out of view", "Cut off", "row 5"] {
        let output = keys(&[&format!("find|ferb-keys|{name}|200")]);
        assert_eq!(
            output.status.code(),
            Some(1),
            "{name}: {}{}",
            said(&output),
            told(&output)
        );
        // What is there but cannot be reached is told apart from what is not there.
        let there = ["Out of view", "Cut off"].contains(&name);
        assert_eq!(
            told(&output).contains("cut off where it is"),
            there,
            "{name}: {}",
            told(&output)
        );
    }
}

#[test]
fn a_click_at_that_place_presses_it() {
    let output = keys(&["click|Press me"]);
    assert!(output.status.success(), "{}", told(&output));
    assert!(said(&output).contains("pressed"), "{}", said(&output));
}

#[test]
fn a_name_that_is_not_there_fails_and_says_what_is() {
    let output = keys(&["find|ferb-keys|Cancel|200"]);
    assert_eq!(output.status.code(), Some(1), "{}", told(&output));
    assert!(told(&output).contains("Press me"), "{}", told(&output));
    let output = keys(&["find|no such window|Press me|200"]);
    assert_eq!(output.status.code(), Some(1), "{}", told(&output));
}

/// What `find` printed and ended with for each name, on a WPF window, and all that it told.
fn wpf(names: &[&str]) -> (Vec<(Vec<String>, i32)>, String) {
    let script = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("wpf.ps1");
    let mut run = Command::new(TOOL);
    run.env_remove("FERB_POINTER")
        .args(["run", "--timeout", "60", "--", "powershell", "-NoProfile"]);
    run.args(["-ExecutionPolicy", "Bypass", "-File"])
        .arg(script)
        .arg(names.join("|"));
    let output = run.output().unwrap();
    assert!(output.status.success(), "{}", told(&output));
    let mut found = Vec::new();
    let mut places = Vec::new();
    for line in said(&output).lines() {
        if let Some(ended) = line.strip_prefix("ended ") {
            let code = ended.rsplit_once(": ").unwrap().1.parse().unwrap();
            found.push((std::mem::take(&mut places), code));
        } else if !line.starts_with("asked ") {
            places.push(line.to_owned());
        }
    }
    assert_eq!(found.len(), names.len(), "{}", said(&output));
    (found, told(&output))
}

#[test]
fn in_an_app_that_draws_itself_a_thing_is_given_once_and_only_where_it_shows() {
    // The list is 60 high and each of its buttons 30, so it shows two of them.
    let (found, _) = wpf(&["item 1", "under", "item 3", "item 20", "kept away"]);
    assert_eq!(found[0].0.len(), 1, "{found:?}");
    assert_eq!(found[1].0.len(), 1, "{found:?}");
    assert_eq!((found[0].1, found[1].1), (0, 0), "{found:?}");
    assert_eq!((found[2].1, found[3].1), (1, 1), "{found:?}");
    // In view, but the app says that it is not on the screen.
    assert_eq!(found[4].1, 1, "{found:?}");
}

#[test]
fn a_very_long_name_is_cut_short_when_the_names_are_told() {
    let (_, told) = wpf(&["nothing such"]);
    assert!(
        told.contains(&"y".repeat(60)) && !told.contains(&"y".repeat(61)),
        "{told}"
    );
}
