//! `ferb measure`, `ferb compare` and `ferb leak`: numbers that are only given when they can be trusted.
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TOOL: &str = env!("CARGO_BIN_EXE_ferb");

fn file(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("ferb-measure-{}-{name}", std::process::id()));
    let _ = std::fs::remove_file(&path);
    path
}

fn told(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn said(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// Runs these commands of the tool on a pad. The screen is what `screen` says, whatever it is on this PC.
fn pad(screen: &str, variables: &[(&str, &str)], commands: &[&str]) -> Output {
    let example = PathBuf::from(TOOL).with_file_name("examples").join("pad.exe");
    let mut run = Command::new(TOOL);
    run.env_remove("FERB_POINTER").env("FERB_SCREEN", screen);
    run.envs(variables.iter().copied());
    run.args(["run", "--timeout", "60", "--"]).arg(example);
    run.args(["script", "wait|window|ferb-pad"])
        .args(commands)
        .output()
        .unwrap()
}

/// The number behind this name, in the first sample of the file.
fn number(samples: &Path, name: &str) -> f64 {
    let samples = std::fs::read_to_string(samples).unwrap();
    let first = samples.lines().next().unwrap();
    let (_, after) = first.split_once(&format!("\"{name}\":")).unwrap();
    after.split([',', '}']).next().unwrap().parse().unwrap()
}

#[test]
fn the_memory_and_the_work_of_the_app_are_measured() {
    let samples = file("idle");
    let measure = format!("measure|ferb-pad|--for|1|--save|{}", samples.display());
    let output = pad("on", &[], &[&measure, &measure]);
    assert!(output.status.success(), "{}", told(&output));
    assert!(
        said(&output).contains("private") && said(&output).contains("pad.exe"),
        "{}",
        said(&output)
    );
    // Each measurement is added to the file.
    assert_eq!(std::fs::read_to_string(&samples).unwrap().lines().count(), 2);
    let private = number(&samples, "private_mb");
    assert!((0.3..100.0).contains(&private), "{private}");
    // It only waits for messages. What it did to start is not counted.
    let work = number(&samples, "mcycles_per_s");
    assert!(work < 30.0, "{work}");
    assert_eq!(number(&samples, "processes"), 1.0);

    let busy = file("busy");
    let measure = format!("measure|ferb-pad|--for|1|--save|{}", busy.display());
    let output = pad("on", &[("PAD_BUSY", "1")], &[&measure]);
    assert!(output.status.success(), "{}", told(&output));
    assert!(number(&busy, "mcycles_per_s") > 100.0, "{}", said(&output));
    assert!(number(&busy, "cpu_percent") > 20.0, "{}", said(&output));
    std::fs::remove_file(samples).unwrap();
    std::fs::remove_file(busy).unwrap();
}

#[test]
fn nothing_is_measured_with_the_screen_off_or_locked() {
    let samples = file("off");
    let measure = format!("measure|ferb-pad|--save|{}", samples.display());
    for screen in ["off", "locked"] {
        let output = pad(screen, &[], &[&measure]);
        assert_eq!(output.status.code(), Some(77), "{}", told(&output));
        assert!(told(&output).contains(screen), "{}", told(&output));
        assert!(!samples.exists());
        let output = pad(screen, &[], &["leak|ferb-pad|8|--|cmd|/c|exit"]);
        assert_eq!(output.status.code(), Some(77), "{}", told(&output));
    }
}

#[test]
fn a_window_that_is_not_there_is_not_counted() {
    let output = pad("on", &[], &["measure|nothing by this name"]);
    assert_eq!(output.status.code(), Some(77), "{}", told(&output));
}

fn leak(keeps: Option<&str>, times: u32) -> Output {
    let variables: Vec<(&str, &str)> = keeps.map(|keeps| ("PAD_KEEPS", keeps)).into_iter().collect();
    let leak = format!("leak|ferb-pad|{times}|--|{TOOL}|mouse|up");
    pad("on", &variables, &["mouse|move|60|60|0", &leak])
}

#[test]
fn memory_that_keeps_growing_fails_and_a_cache_does_not() {
    let grows = leak(Some("always"), 12);
    assert_eq!(grows.status.code(), Some(1), "{}{}", said(&grows), told(&grows));
    assert!(told(&grows).contains("still growing"), "{}", told(&grows));
    for keeps in [Some("3"), None] {
        let levels = leak(keeps, 12);
        assert!(
            levels.status.success(),
            "{keeps:?}: {}{}",
            said(&levels),
            told(&levels)
        );
        assert!(said(&levels).contains("levels off"), "{}", said(&levels));
    }
}

#[test]
fn growth_that_began_along_the_way_is_not_counted() {
    // A cache that fills late looks the same as a leak that begins late: from the 8th time of 16, or from the 12th.
    for keeps in ["after:7", "after:11"] {
        let output = leak(Some(keeps), 16);
        assert_eq!(
            output.status.code(),
            Some(77),
            "{keeps}: {}{}",
            said(&output),
            told(&output)
        );
        assert!(told(&output).contains("more times"), "{}", told(&output));
    }
}

#[test]
fn a_command_that_fails_says_nothing_about_a_leak() {
    let output = pad("on", &[], &["leak|ferb-pad|8|--|cmd|/c|exit 1"]);
    assert_eq!(output.status.code(), Some(77), "{}", told(&output));
}

/// Writes samples and compares the two files.
fn compare(old: &[f64], new: &[f64]) -> Output {
    let write = |name: &str, values: &[f64]| {
        let path = file(name);
        let line = |value: &f64| format!("{{\"private_mb\":{value},\"screen\":\"on\"}}\n");
        std::fs::write(&path, values.iter().map(line).collect::<String>()).unwrap();
        path
    };
    let key = old
        .iter()
        .chain(new)
        .map(|value| value.to_string())
        .collect::<String>();
    let files = [
        write(&format!("old-{key}"), old),
        write(&format!("new-{key}"), new),
    ];
    let output = Command::new(TOOL).arg("compare").args(&files).output().unwrap();
    files.iter().for_each(|file| std::fs::remove_file(file).unwrap());
    output
}

#[test]
fn only_a_difference_beyond_the_noise_counts() {
    let old = [10.0, 10.2, 10.4, 10.1, 10.3];
    let worse = compare(&old, &[11.0, 11.2, 11.4, 11.1, 11.3]);
    assert_eq!(worse.status.code(), Some(1), "{}{}", said(&worse), told(&worse));
    assert!(said(&worse).contains("worse"), "{}", said(&worse));
    let better = compare(&old, &[9.0, 9.2, 9.4, 9.1, 9.3]);
    assert!(
        better.status.success() && said(&better).contains("better"),
        "{}",
        said(&better)
    );
    // The medians differ, but one new sample is as low as an old one.
    let noise = compare(&old, &[10.4, 11.2, 11.4, 11.1, 11.3]);
    assert!(
        noise.status.success() && said(&noise).contains("same"),
        "{}",
        said(&noise)
    );
}

#[test]
fn what_cannot_be_compared_is_not_counted() {
    let few = compare(&[10.0, 10.1, 10.2, 10.3], &[12.0, 12.1, 12.2, 12.3]);
    assert_eq!(few.status.code(), Some(77), "{}", told(&few));
    let write = |name: &str, line: &str| {
        let path = file(name);
        std::fs::write(&path, format!("{line}\n").repeat(5)).unwrap();
        path
    };
    let on = write("on", r#"{"private_mb":1,"screen":"on"}"#);
    for (name, line, code) in [
        ("other-screen", r#"{"private_mb":1,"screen":"off"}"#, 77),
        ("other-numbers", r#"{"frame_ms":1,"screen":"on"}"#, 77),
        ("broken", "private_mb 1", 2),
    ] {
        let other = write(name, line);
        let output = Command::new(TOOL)
            .arg("compare")
            .args([&on, &other])
            .output()
            .unwrap();
        assert_eq!(
            output.status.code(),
            Some(code),
            "{name}: {}{}",
            said(&output),
            told(&output)
        );
        std::fs::remove_file(other).unwrap();
    }
    std::fs::remove_file(on).unwrap();
}
